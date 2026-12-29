//! Calls from the windows program, and their answers.

use super::super::outbox::Outbox;
use super::super::wire::{Frame, Head};
use super::PAGE;
use crate::app_core::{self, Core};
use crate::system::screen::{self};
use crate::system::stay_alive::{self, caught};
use std::sync::Arc;
use tauri::http::{HeaderMap, HeaderName, HeaderValue};
use tauri::ipc::{CallbackFn, InvokeBody, InvokeResponse, InvokeResponseBody};
use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime, INVOKE_KEY};
use tauri::webview::InvokeRequest;
use tauri::{App, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

/// Runs the commands. Tauri needs a page to send them from; this one is never drawn.
pub(super) struct Engine {
    page: WebviewWindow<MockRuntime>,
    url: Url,
    _app: App<MockRuntime>,
}

/// The answer to a command. If it fails badly nobody gives one, not even an error, and the key
/// on the page would wait for ever. So this does when it is thrown away.
pub(super) struct Owed {
    pub(super) to: Option<Arc<Outbox>>,
    pub(super) id: u64,
    pub(super) cmd: String,
}

pub(super) struct Call {
    pub(super) id: u64,
    pub(super) cmd: String,
    pub(super) headers: Vec<(String, String)>,
    pub(super) raw: bool,
    pub(super) body: Vec<u8>,
}

pub(super) fn header_map(all: Vec<(String, String)>) -> HeaderMap {
    all.into_iter()
        .filter_map(|(k, v)| {
            let name = HeaderName::try_from(k).ok()?;
            Some((name, HeaderValue::try_from(v).ok()?))
        })
        .collect()
}

pub(super) fn answer(id: u64, response: InvokeResponse) -> Frame {
    let (ok, raw, body) = match response {
        InvokeResponse::Ok(InvokeResponseBody::Json(s)) => (true, false, s.into_bytes()),
        InvokeResponse::Ok(InvokeResponseBody::Raw(b)) => (true, true, b),
        InvokeResponse::Err(e) => (false, false, e.0.to_string().into_bytes()),
    };
    Frame {
        head: Head::Answer { id, ok, raw },
        body,
    }
}

impl Engine {
    pub(super) fn new(core: &Core) -> Result<Self, String> {
        let app = core
            .manage(mock_builder())
            .invoke_handler(app_core::commands())
            .build(mock_context(noop_assets()))
            .map_err(|e| e.to_string())?;
        let page = WebviewWindowBuilder::new(&app, screen::MAIN, WebviewUrl::default())
            .build()
            .map_err(|e| e.to_string())?;
        let url = Url::parse(PAGE).map_err(|e| e.to_string())?;
        Ok(Self {
            page,
            url,
            _app: app,
        })
    }

    /// The answer goes to the windows that asked, also when it takes long and others came.
    pub(super) fn call(&self, out: &Arc<Outbox>, call: Call) {
        let id = call.id;
        let refuse = |why: String| out.push(answer(id, InvokeResponse::Err(why.into())));
        let body = if call.raw {
            InvokeBody::Raw(call.body)
        } else {
            match serde_json::from_slice(&call.body) {
                Ok(v) => InvokeBody::Json(v),
                Err(e) => return refuse(format!("{}: {e}", call.cmd)),
            }
        };
        let request = InvokeRequest {
            cmd: call.cmd.clone(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: self.url.clone(),
            body,
            headers: header_map(call.headers),
            invoke_key: INVOKE_KEY.to_owned(),
        };
        let page: tauri::Webview<MockRuntime> = self.page.as_ref().clone();
        let owed = Owed {
            to: Some(Arc::clone(out)),
            id,
            cmd: call.cmd,
        };
        // A command that fails badly must not take the recording with it.
        let _ = caught(|| {
            page.on_message(
                request,
                Box::new(move |_, _, response, _, _| owed.answer(response)),
            );
        });
    }
}

impl Owed {
    fn answer(mut self, response: InvokeResponse) {
        if let Some(to) = self.to.take() {
            to.push(answer(self.id, response));
        }
    }
}

impl Drop for Owed {
    fn drop(&mut self) {
        if let Some(to) = self.to.take() {
            let why = stay_alive::failed(&self.cmd);
            to.push(answer(self.id, InvokeResponse::Err(why.into())));
        }
    }
}

impl Call {
    /// Without anything to go with it, and nobody waits for the answer.
    pub(super) fn plain(cmd: &str) -> Self {
        Self {
            id: 0,
            cmd: cmd.into(),
            headers: Vec::new(),
            raw: false,
            body: b"{}".to_vec(),
        }
    }
}
