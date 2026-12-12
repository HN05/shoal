use std::{cell::RefCell, rc::Rc, sync::Arc};

use anyhow::{Context as _, Result, anyhow};
use shoal_client::{
    gateway::{Browser, Device, Keeper, Kept, SignIn, Web, sign_in},
    platform::Boxed,
};
use shoal_ids::device_ids::DeviceId;
use shoal_protocol::apps::store::AppScope;
use tokio::sync::oneshot;
use wasm_bindgen::{JsCast as _, JsValue, closure::Closure};
use web_sys::{HtmlInputElement, MessageEvent, Window};

/// Where the page keeps its device.
const KEPT: &str = "shoal-sign-in-page-device";

/// The device the page signed in, if any.
type Signed = Rc<RefCell<Option<Device>>>;

pub(crate) fn start() {
    let signed: Signed = Rc::default();
    if let Ok(Some(kept)) = stored() {
        log(&format!("kept device {}", kept.device));
        *signed.borrow_mut() = Some(device(kept));
    }
    on_click("sign-in", signed.clone(), |signed| async move {
        let device = sign_in(Web::new(), &Popup, Arc::new(LocalStorage), sign_in_for()?).await?;
        watch_signed_out(&device);
        *signed.borrow_mut() = Some(device);
        Ok("signed in".into())
    });
    on_click("call", signed.clone(), |signed| async move {
        let device = signed_in(&signed)?;
        let listed = shoal_client::apps::list(
            &device,
            "quay".parse()?,
            AppScope::Device,
            Default::default(),
        );
        Ok(format!(
            "Shoal listed {} of the device's entries",
            listed.await?.len()
        ))
    });
    on_click("renew", signed.clone(), |signed| async move {
        signed_in(&signed)?.renew().await?;
        Ok("renewed".into())
    });
    on_click("sign-out", signed, |signed| async move {
        let device = signed_in(&signed)?;
        let revoked = device.sign_out().await?;
        Ok(format!("signed out: {revoked:?}"))
    });
}

fn device(kept: Kept) -> Device {
    let device = Device::new(Web::new(), kept, Arc::new(LocalStorage));
    watch_signed_out(&device);
    device
}

/// Log once the device is signed out.
fn watch_signed_out(device: &Device) {
    let mut signed_out = device.signed_out();
    wasm_bindgen_futures::spawn_local(async move {
        if signed_out.wait_for(Option::is_some).await.is_ok() {
            let why = signed_out.borrow().clone();
            log(&format!(
                "the app heard: {}",
                why.map(|why| why.to_string()).unwrap_or_default()
            ));
        }
    });
}

fn signed_in(signed: &Signed) -> Result<Device> {
    signed.borrow().clone().context("no device signed in")
}

/// The sign-in to the gateway the page names, as a client of its own
/// origin.
fn sign_in_for() -> Result<SignIn> {
    let window = window()?;
    let origin = window.location().origin().map_err(js)?;
    let gateway = (document()?.get_element_by_id("gateway"))
        .context("the page has no gateway field")?
        .unchecked_into::<HtmlInputElement>()
        .value();
    Ok(SignIn {
        gateway: gateway.parse()?,
        client: origin.parse()?,
        redirect: format!("{origin}/signed-in.html"),
        name: "Sign-in page".parse()?,
    })
}

/// Run `action` with the signed-in device on each click of the button
/// `id`, and log how it ended.
fn on_click<F>(id: &str, signed: Signed, action: impl Fn(Signed) -> F + 'static)
where
    F: Future<Output = Result<String>> + 'static,
{
    let Ok(Some(button)) = document().map(|document| document.get_element_by_id(id)) else {
        return;
    };
    let clicked = Closure::<dyn FnMut()>::new(move || {
        let done = action(signed.clone());
        wasm_bindgen_futures::spawn_local(async move {
            match done.await {
                Ok(message) => log(&message),
                Err(error) => log(&format!("failed: {error:#}")),
            }
        });
    });
    let _ = button.add_event_listener_with_callback("click", clicked.as_ref().unchecked_ref());
    clicked.forget();
}

/// The sign-in in a popup, whose last page posts its address back.
struct Popup;

impl Browser for Popup {
    fn authorize(&self, url: String) -> Boxed<'_, Result<String>> {
        Box::pin(async move {
            let window = window()?;
            let origin = window.location().origin().map_err(js)?;
            let (returned, returning) = oneshot::channel();
            let returned = RefCell::new(Some(returned));
            let listener = Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| {
                let ours = event.origin() == origin;
                if let (true, Some(address)) = (ours, event.data().as_string())
                    && let Some(returned) = returned.borrow_mut().take()
                {
                    let _ = returned.send(address);
                }
            });
            let callback = listener.as_ref().unchecked_ref();
            window
                .add_event_listener_with_callback("message", callback)
                .map_err(js)?;
            let opened = window.open_with_url_and_target_and_features(
                &url,
                "shoal-sign-in",
                "popup,width=520,height=680",
            );
            let returned = match opened.map_err(js)? {
                Some(_) => returning.await.context("the sign-in's popup went"),
                None => Err(anyhow!("the browser blocked the sign-in's popup")),
            };
            let _ = window.remove_event_listener_with_callback("message", callback);
            returned
        })
    }
}

/// The page keeps its device in local storage, which a page of another
/// origin cannot read.
struct LocalStorage;

impl Keeper for LocalStorage {
    fn load(&self) -> Boxed<'_, Result<Option<Kept>>> {
        Box::pin(async { stored() })
    }

    fn keep<'a>(&'a self, kept: &'a Kept) -> Boxed<'a, Result<()>> {
        Box::pin(async move {
            storage()?
                .set_item(KEPT, &serde_json::to_string(kept)?)
                .map_err(js)
        })
    }

    fn forget<'a>(&'a self, device: &'a DeviceId) -> Boxed<'a, Result<()>> {
        Box::pin(async move {
            let ours = stored()?.is_some_and(|kept| kept.device == *device);
            if ours {
                storage()?.remove_item(KEPT).map_err(js)?;
            }
            Ok(())
        })
    }

    fn exclusively<'a>(&'a self, work: Boxed<'a, ()>) -> Boxed<'a, ()> {
        Box::pin(async move {
            // Without Web Locks, the page renews alone, as one tab does.
            let held = web_lock().await;
            work.await;
            if let Ok(release) = held {
                let _ = release.send(());
            }
        })
    }
}

/// Hold the Web Lock that keeps this origin's tabs from renewing at once,
/// until the sender it gives is used or dropped.
async fn web_lock() -> Result<oneshot::Sender<()>> {
    let navigator = window()?.navigator();
    let locks = js_sys::Reflect::get(&navigator, &JsValue::from_str("locks")).map_err(js)?;
    let request: js_sys::Function = js_sys::Reflect::get(&locks, &JsValue::from_str("request"))
        .map_err(js)?
        .dyn_into()
        .map_err(js)?;
    let (granted, granting) = oneshot::channel::<()>();
    let (release, released) = oneshot::channel::<()>();
    let held = Closure::once_into_js(move |_lock: JsValue| -> js_sys::Promise {
        let _ = granted.send(());
        wasm_bindgen_futures::future_to_promise(async move {
            let _ = released.await;
            Ok(JsValue::UNDEFINED)
        })
    });
    let name = JsValue::from_str("shoal-device-renewal");
    request.call2(&locks, &name, &held).map_err(js)?;
    granting
        .await
        .context("the browser dropped the lock request")?;
    Ok(release)
}

fn stored() -> Result<Option<Kept>> {
    let text = storage()?.get_item(KEPT).map_err(js)?;
    text.map(|text| serde_json::from_str(&text).context("read the kept device"))
        .transpose()
}

fn storage() -> Result<web_sys::Storage> {
    (window()?.local_storage().map_err(js)?).context("the browser keeps no local storage")
}

fn window() -> Result<Window> {
    web_sys::window().context("the page runs in no window")
}

fn document() -> Result<web_sys::Document> {
    window()?.document().context("the window shows no document")
}

fn log(line: &str) {
    if let Ok(Some(log)) = document().map(|document| document.get_element_by_id("log")) {
        let text = log.text_content().unwrap_or_default();
        log.set_text_content(Some(&format!("{text}{line}\n")));
    }
}

fn js(value: JsValue) -> anyhow::Error {
    anyhow!(
        "{}",
        value.as_string().unwrap_or_else(|| format!("{value:?}"))
    )
}
