//! Region tokens: the entitlement a client that bought a licensed region shows the tile route
//! (`docs/CHART_ACCESS_CONTROL.md`, "The online token").
//!
//! A token is an HS256 JWT minted by the key issuer, the server that sells access, and verified
//! here with no call to it: tile requests come in bursts, and a network call per tile is ruled
//! out. Its payload names the licensed regions its holder may see, each until its own expiry:
//!
//! ```json
//! { "iss": "https://accounts.example.com", "exp": 1785542400,
//!   "regions": [ { "name": "REGION_A", "exp": 1785542400 },
//!                { "name": "REGION_B", "exp": 1769904000 } ] }
//! ```
//!
//! Njord shares one or more secrets with the issuer (`chartAccessJwtSecrets`) and never mints,
//! refreshes or returns a token itself. A secret is used as the UTF-8 bytes of its configured
//! string. A token is honored when it verifies under any configured secret, which is what lets a
//! secret be replaced: both are listed while tokens of the old one are still about.
//!
//! Everything about a token that is wrong, in any way, yields no region and never an error. The
//! tile route is public, so a request with a bad token is served the public tile.

use axum::http::{HeaderMap, header};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use subtle::ConstantTimeEq;

use crate::config::Secret;
use crate::signature::hmac;

/// The only signing algorithm accepted. A token that names another, `none` included, is not
/// verified at all.
const ALGORITHM: &str = "HS256";

#[derive(Deserialize)]
struct Header {
    alg: String,
}

#[derive(Deserialize)]
struct Claims {
    /// When the whole token stops granting anything, in seconds since the epoch.
    exp: f64,
    #[serde(default)]
    iss: Option<String>,
    #[serde(default)]
    regions: Vec<RegionClaim>,
}

#[derive(Deserialize)]
struct RegionClaim {
    /// A region's configured name (`regionExports[].name`).
    name: String,
    /// When the holder's access to this region ends, in seconds since the epoch.
    exp: f64,
}

/// The token of an `Authorization: Bearer <token>` header, when the request carries one.
pub fn bearer(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then_some(token.trim())
        .filter(|token| !token.is_empty())
}

/// The names of the regions `token` grants at `now` (seconds since the epoch): the entries of its
/// `regions` claim whose own `exp` has not passed.
///
/// The names are the token's, not yet matched against the configured regions; the caller keeps
/// those that are licensed regions it knows. The result is empty, never an error, unless all of
/// this holds:
/// - the token is three base64url parts, `header.payload.signature`, without padding;
/// - the header's `alg` is `HS256`;
/// - the signature is the HMAC-SHA256 of `header.payload` under one of `secrets`, compared in
///   constant time;
/// - the payload is JSON with a numeric `exp` in the future and a well-formed `regions` array;
/// - `iss` equals `issuer`, when an issuer is configured.
pub fn regions(token: &str, secrets: &[Secret], issuer: Option<&str>, now: f64) -> Vec<String> {
    verified_claims(token, secrets)
        .filter(|claims| claims.exp > now)
        .filter(|claims| issuer.is_none_or(|expected| claims.iss.as_deref() == Some(expected)))
        .map(|claims| {
            claims
                .regions
                .into_iter()
                .filter(|region| region.exp > now)
                .map(|region| region.name)
                .collect()
        })
        .unwrap_or_default()
}

/// The claims of a token whose signature verifies under one of `secrets`.
fn verified_claims(token: &str, secrets: &[Secret]) -> Option<Claims> {
    let mut parts = token.split('.');
    let (header, payload, signature) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let decode = |part: &str| URL_SAFE_NO_PAD.decode(part).ok();
    let header_json: Header = serde_json::from_slice(&decode(header)?).ok()?;
    if header_json.alg != ALGORITHM {
        return None;
    }
    let signature = decode(signature)?;
    let verifies = secrets.iter().any(|secret| {
        let expected = hmac(secret.expose(), &[header, ".", payload]);
        bool::from(expected.ct_eq(&signature))
    });
    if !verifies {
        return None;
    }
    serde_json::from_slice(&decode(payload)?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    const NOW: f64 = 1_800_000_000.0;
    const SECRET: &str = "the issuer's secret";

    fn secrets(values: &[&str]) -> Vec<Secret> {
        values.iter().map(|v| Secret::from(*v)).collect()
    }

    /// A compact JWT of `header` and `payload` signed with `secret`.
    fn mint(header: &Value, payload: &Value, secret: &str) -> String {
        let part = |v: &Value| URL_SAFE_NO_PAD.encode(serde_json::to_vec(v).unwrap());
        let (header, payload) = (part(header), part(payload));
        let signature = URL_SAFE_NO_PAD.encode(hmac(secret, &[&header, ".", &payload]));
        format!("{header}.{payload}.{signature}")
    }

    fn hs256() -> Value {
        json!({ "alg": "HS256", "typ": "JWT" })
    }

    fn payload() -> Value {
        json!({
            "sub": "user_8f3a1c",
            "iss": "https://accounts.example.com",
            "iat": NOW - 100.0,
            "exp": NOW + 1000.0,
            "regions": [
                { "name": "REGION_A", "exp": NOW + 1000.0 },
                { "name": "REGION_B", "exp": NOW + 10.0 },
            ],
        })
    }

    fn granted(token: &str) -> Vec<String> {
        regions(token, &secrets(&[SECRET]), None, NOW)
    }

    #[test]
    fn a_valid_token_grants_its_unexpired_regions() {
        let token = mint(&hs256(), &payload(), SECRET);
        assert_eq!(granted(&token), ["REGION_A", "REGION_B"]);
        assert_eq!(
            regions(&token, &secrets(&[SECRET]), None, NOW + 500.0),
            ["REGION_A"],
            "each region expires on its own"
        );
        assert!(
            regions(&token, &secrets(&[SECRET]), None, NOW + 1000.0).is_empty(),
            "at its own exp the token grants nothing"
        );
        let mut later = payload();
        later["regions"][0]["exp"] = json!(NOW + 5000.0);
        assert!(
            regions(
                &mint(&hs256(), &later, SECRET),
                &secrets(&[SECRET]),
                None,
                NOW + 2000.0
            )
            .is_empty(),
            "a region cannot outlive the token that carries it"
        );
    }

    /// A token minted outside this crate, with Python's `hmac` and `base64`, as the key issuer
    /// mints one: the verifier is not only checked against tokens this module's own helper signs.
    #[test]
    fn a_token_minted_elsewhere_verifies() {
        const TOKEN: &str = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiJ1c2VyXzhmM2ExYyIsIml\
zcyI6Imh0dHBzOi8vYWNjb3VudHMuZXhhbXBsZS5jb20iLCJpYXQiOjE3NTMxMDAwMDAsImV4cCI6NDEwMjQ0NDgwMCwicmV\
naW9ucyI6W3sibmFtZSI6IlJFR0lPTl9BIiwiZXhwIjo0MTAyNDQ0ODAwfSx7Im5hbWUiOiJSRUdJT05fQiIsImV4cCI6MTc\
2OTkwNDAwMH1dfQ.mqQn7KbKa2dc6nJF5GHc8aX1d4ln63AG28zFsf-Jr2Y";
        let secret = secrets(&["a secret shared with the key issuer"]);
        let issuer = Some("https://accounts.example.com");
        // REGION_B expired on 2026-02-01, REGION_A and the token expire in 2100.
        assert_eq!(regions(TOKEN, &secret, issuer, NOW), ["REGION_A"]);
        assert_eq!(
            regions(TOKEN, &secret, issuer, 1_760_000_000.0),
            ["REGION_A", "REGION_B"]
        );
        assert!(regions(TOKEN, &secrets(&["another secret"]), issuer, NOW).is_empty());
    }

    #[test]
    fn a_token_verifies_under_any_configured_secret_and_no_other() {
        let token = mint(&hs256(), &payload(), SECRET);
        assert!(regions(&token, &[], None, NOW).is_empty(), "no secret");
        assert!(regions(&token, &secrets(&["another"]), None, NOW).is_empty());
        for listed in [&[SECRET, "new"][..], &["new", SECRET][..]] {
            assert_eq!(regions(&token, &secrets(listed), None, NOW).len(), 2);
        }
        let newer = mint(&hs256(), &payload(), "new");
        assert_eq!(
            regions(&newer, &secrets(&[SECRET, "new"]), None, NOW).len(),
            2
        );
        assert!(
            regions(&token, &secrets(&["new"]), None, NOW).is_empty(),
            "a token of a secret that was removed grants nothing"
        );
    }

    #[test]
    fn the_issuer_is_checked_only_when_one_is_configured() {
        let token = mint(&hs256(), &payload(), SECRET);
        let with = |issuer| regions(&token, &secrets(&[SECRET]), Some(issuer), NOW);
        assert_eq!(with("https://accounts.example.com").len(), 2);
        assert!(with("https://other.example.com").is_empty());
        let mut anonymous = payload();
        anonymous.as_object_mut().unwrap().remove("iss");
        let token = mint(&hs256(), &anonymous, SECRET);
        assert_eq!(regions(&token, &secrets(&[SECRET]), None, NOW).len(), 2);
        assert!(
            regions(
                &token,
                &secrets(&[SECRET]),
                Some("https://accounts.example.com"),
                NOW
            )
            .is_empty(),
            "a token with no issuer does not satisfy a configured one"
        );
    }

    #[test]
    fn only_hs256_is_verified() {
        for alg in ["none", "HS512", "RS256", "hs256", ""] {
            let token = mint(&json!({ "alg": alg, "typ": "JWT" }), &payload(), SECRET);
            assert!(granted(&token).is_empty(), "{alg:?}");
        }
        let unsigned = mint(&json!({ "alg": "none" }), &payload(), SECRET);
        let unsigned = format!("{}.", unsigned.rsplit_once('.').unwrap().0);
        assert!(
            granted(&unsigned).is_empty(),
            "alg none with an empty signature"
        );
        assert!(granted(&mint(&json!({ "typ": "JWT" }), &payload(), SECRET)).is_empty());
    }

    #[test]
    fn a_tampered_or_malformed_token_grants_nothing() {
        let token = mint(&hs256(), &payload(), SECRET);
        let (head, signature) = token.rsplit_once('.').unwrap();
        let (header, body) = head.split_once('.').unwrap();

        let mut other = payload();
        other["regions"] = json!([{ "name": "REGION_C", "exp": NOW + 1000.0 }]);
        let forged_body = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&other).unwrap());
        assert!(granted(&format!("{header}.{forged_body}.{signature}")).is_empty());

        for malformed in [
            String::new(),
            "not a token".to_owned(),
            head.to_owned(),
            format!("{token}.extra"),
            format!("{header}.{body}."),
            format!("{header}.{body}.!!!"),
            format!("{header}.!!!.{signature}"),
            format!("!!!.{body}.{signature}"),
            format!("{header}.{body}.{signature}="),
            format!(".{body}.{signature}"),
            "..".to_owned(),
        ] {
            assert!(granted(&malformed).is_empty(), "{malformed:?}");
        }
        // Correctly signed, and not the claims of a region token.
        for bad in [
            json!("a string"),
            json!({ "regions": [] }),
            json!({ "exp": "soon", "regions": [] }),
            json!({ "exp": NOW + 1000.0, "regions": "REGION_A" }),
            json!({ "exp": NOW + 1000.0, "regions": [{ "name": "REGION_A" }] }),
            json!({ "exp": NOW + 1000.0, "regions": [{ "exp": NOW + 1000.0 }] }),
            json!({ "exp": NOW + 1000.0, "regions": ["REGION_A"] }),
        ] {
            assert!(granted(&mint(&hs256(), &bad, SECRET)).is_empty(), "{bad}");
        }
        assert!(
            granted(&mint(&hs256(), &json!({ "exp": NOW + 1000.0 }), SECRET)).is_empty(),
            "a token with no regions claim is valid and grants none"
        );
    }

    #[test]
    fn the_token_is_read_from_a_bearer_authorization_header() {
        let headers = |value: &str| {
            let mut h = HeaderMap::new();
            h.insert(header::AUTHORIZATION, value.parse().unwrap());
            h
        };
        assert_eq!(bearer(&headers("Bearer abc.def.ghi")), Some("abc.def.ghi"));
        assert_eq!(bearer(&headers("bearer abc")), Some("abc"));
        assert_eq!(bearer(&headers("Basic YWRtaW46YWRtaW4=")), None);
        assert_eq!(bearer(&headers("Bearer ")), None);
        assert_eq!(bearer(&headers("abc.def.ghi")), None);
        assert_eq!(bearer(&HeaderMap::new()), None);
    }
}
