//! The layer page, `/layer/<OBJL>`: where a layer's features are, five per page.
//!
//! The page needs no login. A visitor is listed the features of unrestricted charts; the admin,
//! whose stored signature goes with each request, is listed those of restricted charts too. The
//! page shows the layer's feature totals of both kinds, and tells a visitor how many features
//! were left out of the list.

use leptos::prelude::*;
use leptos::task::spawn_local;
use njord_model::LayerQueryResultPage;
use serde_json::Value;

use crate::api;
use crate::routing::NjordRoute;
use crate::state::Async;
use crate::store::{MapLocation, store};
use crate::ui::components::render_async;

fn is_empty(v: &Value) -> bool {
    match v {
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        Value::String(s) => s.is_empty(),
        Value::Null => true,
        Value::Bool(_) | Value::Number(_) => false,
    }
}

#[component]
pub fn LayerPage(name: String) -> impl IntoView {
    let s = store();
    let logged_in = Memo::new(move |_| s.admin.with(|a| a.is_logged_in()));
    let pages = RwSignal::new(Async::<Vec<LayerQueryResultPage>>::Uninitialized);
    let layer = name.clone();
    let reload = move || {
        let layer = layer.clone();
        pages.set(Async::Loading(None));
        spawn_local(async move {
            let signature = s.signature();
            let first = api::features_by_layer(&layer, 0, signature.as_ref()).await;
            let _ = pages.try_set(Async::from_result(first, None).map(|p| vec![p]));
        });
    };
    // The first load, and a fresh one on every login and logout: the two lists differ by the
    // restricted charts' features.
    let load = reload.clone();
    Effect::new(move || {
        logged_in.track();
        load();
    });
    let layer = name.clone();
    let next_page = move || {
        let Async::Complete(list) = pages.get_untracked() else {
            return;
        };
        let layer = layer.clone();
        spawn_local(async move {
            let id = list.last().map_or(0, |p| p.last_id);
            let signature = s.signature();
            let next = api::features_by_layer(&layer, id, signature.as_ref()).await;
            let _ = pages.try_set(Async::from_result(next, None).map(|p| {
                let mut list = list;
                list.push(p);
                list
            }));
        });
    };
    let title = format!("Chart Locations for layer {name}");
    view! {
        <h1>{title}</h1>
        {move || {
            let next_page = next_page.clone();
            let logged_in = logged_in.get();
            render_async(pages.get(), reload.clone(), move |pages| {
                let more = pages.last().is_some_and(|p| p.last_id != 0);
                // The totals count the whole layer and are the same on every page.
                let (unrestricted, restricted) = pages
                    .first()
                    .map_or((0, 0), |p| (p.total_unrestricted, p.total_restricted));
                let totals = format!(
                    "{unrestricted} feature(s) in unrestricted charts, {restricted} in restricted charts"
                );
                let login_needed = (restricted != 0 && !logged_in).then(|| {
                    let text = format!(
                        "{restricted} feature(s) are in restricted charts and need an admin login"
                    );
                    view! { {text} <br/> }
                });
                let more_button = move || {
                    let next_page = next_page.clone();
                    more.then(|| view! {
                        <button class="nj-btn nj-btn-sm nj-btn-outline-success" on:click=move |_| next_page()>
                            "Load more"
                        </button>
                    })
                };
                let items: Vec<_> = pages.into_iter().flat_map(|p| p.items).collect();
                let count = format!("{} feature(s) found", items.len());
                let list = items
                    .into_iter()
                    .map(|item| {
                        let location = MapLocation {
                            latitude: item.lat,
                            longitude: item.lng,
                            zoom: item.zoom as f64,
                        };
                        let props = item
                            .props
                            .iter()
                            .filter(|(_, v)| !is_empty(v))
                            .map(|(k, v)| view! { <div><b>{format!("{k}: {v}")}</b></div> })
                            .collect_view();
                        view! {
                            <li class="my-1">
                                {format!(
                                    "{} {} {} {} {} ",
                                    item.chart_name, item.lat, item.lng, item.zoom, item.geom_type
                                )}
                                <button
                                    class="nj-btn nj-btn-sm nj-btn-outline-secondary"
                                    on:click=move |_| {
                                        s.set_location(location, true);
                                        s.push_page(NjordRoute::Enc);
                                    }
                                >
                                    "ENC Zoom"
                                </button>
                                {props}
                            </li>
                        }
                    })
                    .collect_view();
                view! {
                    <b>{count}</b>
                    <br/>
                    {totals}
                    <br/>
                    {login_needed}
                    {more_button()}
                    <ol>{list}</ol>
                    {more_button()}
                }
                .into_any()
            })
        }}
    }
}
