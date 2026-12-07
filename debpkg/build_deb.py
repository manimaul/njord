#!/usr/bin/env python3
"""
Build a Debian package for the Njord Marine ENC Chart Server.

Usage:
    python3 build_deb.py [--version VERSION]

Prerequisites (run from the repo root first):
    cargo build --release -p njord-server
    (cd crates/njord-web && trunk build --release)

The script expects to be run from the debpkg/ directory or the repo root.
"""

import argparse
import os
import shutil
import subprocess
import sys
import textwrap
from pathlib import Path


PACKAGE_NAME = "njord"
MAINTAINER = "Njord Maintainers <info@mxmariner.com>"
DESCRIPTION = "Njord Marine ENC Chart Server (S-57 → MVT tiles)"

def _host_architecture() -> str:
    result = subprocess.run(["dpkg", "--print-architecture"], capture_output=True, text=True)
    if result.returncode == 0:
        return result.stdout.strip()
    # fallback: map uname machine to Debian arch names
    import platform
    machine = platform.machine()
    return {"x86_64": "amd64", "aarch64": "arm64"}.get(machine, machine)

# Everything but GDAL and zlib is statically linked into the Rust binary.
# postgresql-postgis pulls in the PostgreSQL server and the PostGIS extension (the postgis package
# alone only Recommends them); python3 runs db_setup.sh, adduser runs in preinst.
DEPENDS = [
    "systemd",
    "adduser",
    "ca-certificates",
    "libgdal36",
    "zlib1g",
    "postgresql-postgis",
    "postgresql-client",
    "python3",
]

SCRIPT_DIR = Path(__file__).resolve().parent
REPO_ROOT = SCRIPT_DIR.parent


def find_server_binary() -> Path:
    p = REPO_ROOT / "target/release/njord-server"
    if not p.exists():
        sys.exit(
            "ERROR: server binary not found. Run:\n"
            "  cargo build --release -p njord-server"
        )
    return p


def find_web_dist() -> Path:
    p = REPO_ROOT / "crates/njord-web/dist"
    if not (p / "index.html").is_file():
        sys.exit(
            "ERROR: web dist not found. Run:\n"
            "  (cd crates/njord-web && trunk build --release)"
        )
    return p


def head_version() -> str:
    """The version of a build made now of the checked-out commit: `<UTC date>-<short git hash>`.

    The server derives the same value when it is built (`crates/njord-server/build.rs`), so the
    package and the server in it report one version when both are built on the same UTC day.
    Exits when git cannot name the commit, as in a container build without the repository:
    `--version` gives the version there.
    """
    from datetime import datetime, timezone
    result = subprocess.run(
        ["git", "-C", str(REPO_ROOT), "rev-parse", "--short", "HEAD"],
        capture_output=True, text=True, check=False,
    )
    git_hash = result.stdout.strip()
    if result.returncode != 0 or not git_hash:
        sys.exit("ERROR: git cannot name the commit to version the package by. Pass --version.")
    return f"{datetime.now(timezone.utc):%Y-%m-%d}-{git_hash}"


def build_package(version: str, architecture: str) -> None:
    pkg_root = SCRIPT_DIR / f"{PACKAGE_NAME}_{version}_{architecture}"
    if pkg_root.exists():
        shutil.rmtree(pkg_root)

    # ── directory layout ────────────────────────────────────────────────────
    debian_dir   = pkg_root / "DEBIAN"
    lib_njord    = pkg_root / "usr/lib/njord"
    share_njord  = pkg_root / "usr/share/njord"
    etc_njord    = pkg_root / "etc/njord"
    systemd_dir  = pkg_root / "usr/lib/systemd/system"

    for d in (debian_dir, lib_njord, share_njord, etc_njord, systemd_dir):
        d.mkdir(parents=True, exist_ok=True)

    # ── server binary ────────────────────────────────────────────────────────
    binary = find_server_binary()
    dest_binary = lib_njord / "njord-server"
    shutil.copy2(binary, dest_binary)
    dest_binary.chmod(0o755)

    # ── server resources (fonts, sprites, JSON data) ─────────────────────────
    src_resources = REPO_ROOT / "crates/njord-server/resources"
    for item in src_resources.iterdir():
        # if item.name == "config":
        #     continue
        dst = lib_njord / item.name
        if item.is_dir():
            shutil.copytree(item, dst, dirs_exist_ok=True)
        else:
            shutil.copy2(item, dst)

    # ── application.json → debpkg/ (with webStaticContent patched) ──────────
    import json
    app_json_src = src_resources / "config/application.json"
    app_json_dst = lib_njord / "config/application.json"
    config = json.loads(app_json_src.read_text())
    config["webStaticContent"] = "/usr/lib/njord/js"
    config["useTileCache"] = True
    config["chartIngestWorkers"] = 2
    config["pgConnectionInfo"] = "postgresql://admin:admin@localhost:5432/s57server"
    # systemd StateDirectory=njord; /tmp is private to the service and wiped on every restart.
    config["chartTempData"] = "/var/lib/njord"
    # The real key is generated per install by postinst into /etc/njord/njord.env (CHART_SERVER_OPTS),
    # which overrides this placeholder.
    config["adminKey"] = "set-in-/etc/njord/njord.env"
    app_json_dst.write_text(json.dumps(config, indent=4) + "\n")

    shutil.move(app_json_dst, etc_njord / "application.json")

    # ── web frontend ─────────────────────────────────────────────────────────
    web_dist = find_web_dist()
    shutil.copytree(web_dist,  lib_njord / "js", dirs_exist_ok=True)
    # Normalize permissions: dirs 755, files 644 (source files may have tighter perms)
    js_dir = lib_njord / "js"
    for item in js_dir.rglob("*"):
        if item.is_dir():
            item.chmod(0o755)
        else:
            item.chmod(0o644)

    # ── systemd unit ─────────────────────────────────────────────────────────
    shutil.copy2(SCRIPT_DIR / "njord.service", systemd_dir / "njord.service")

    # ── helper scripts ───────────────────────────────────────────────────────
    db_setup = share_njord / "db_setup.sh"
    shutil.copy2(SCRIPT_DIR / "db_setup.sh", db_setup)
    db_setup.chmod(0o755)

    # ── data scripts ─────────────────────────────────────────────────────────
    data_dir = REPO_ROOT / "data"
    for script in sorted(data_dir.glob("*.py")):
        dest = share_njord / script.name
        shutil.copy2(script, dest)
        dest.chmod(0o755)

    # ── DEBIAN/control ───────────────────────────────────────────────────────
    (debian_dir / "control").write_text(
        textwrap.dedent(f"""\
            Package: {PACKAGE_NAME}
            Version: {version}
            Architecture: {architecture}
            Maintainer: {MAINTAINER}
            Depends: {", ".join(DEPENDS)}
            Section: net
            Priority: optional
            Description: {DESCRIPTION}
        """)
    )

    # ── DEBIAN/conffiles ──────────────────────────────────────────────────────
    (debian_dir / "conffiles").write_text("/etc/njord/application.json\n")

    # ── DEBIAN/preinst, postinst, prerm, postrm ──────────────────────────────────────
    for script in ("preinst", "postinst", "prerm", "postrm"):
        dest = debian_dir / script
        shutil.copy2(SCRIPT_DIR / script, dest)
        dest.chmod(0o755)

    # ── build the .deb ───────────────────────────────────────────────────────
    output_deb = SCRIPT_DIR / f"{PACKAGE_NAME}_{version}_{architecture}.deb"
    result = subprocess.run(
        ["dpkg-deb", "--build", "--root-owner-group", str(pkg_root), str(output_deb)],
        check=False,
    )
    if result.returncode != 0:
        sys.exit(f"ERROR: dpkg-deb failed with exit code {result.returncode}")

    # clean up staging tree
    shutil.rmtree(pkg_root)

    print(f"\nPackage built: {output_deb}")
    print(f"Install with:  sudo apt install ./{output_deb.name}")


def main() -> None:
    parser = argparse.ArgumentParser(description="Build Njord Debian package")
    parser.add_argument(
        "--version",
        default=None,
        help="Package version (default: <UTC date>-<short git hash> of the checked-out commit)",
    )
    parser.add_argument(
        "--architecture",
        default=None,
        help="Override target architecture (default: detected via dpkg --print-architecture)",
    )
    args = parser.parse_args()

    version = args.version or head_version()
    architecture = args.architecture or _host_architecture()
    print(f"Building {PACKAGE_NAME} {version} ({architecture}) …")
    build_package(version, architecture)


if __name__ == "__main__":
    main()
