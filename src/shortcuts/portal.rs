//! Shortcuts through the GlobalShortcuts portal (KDE Plasma and other
//! non-GNOME desktops). The desktop may ask the user to confirm the keys and
//! lets them change them in its own settings.

use ashpd::desktop::global_shortcuts::{BindShortcutsOptions, GlobalShortcuts, NewShortcut};
use futures_util::StreamExt;
use gtk::glib;

use super::Binding;
use super::accel::Accel;

/// A running portal session. Dropping it stops listening.
pub struct Session(glib::JoinHandle<()>);

impl Drop for Session {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Bind `bindings` and send the id of each shortcut pressed to `activated`.
pub fn start(bindings: Vec<Binding>, activated: async_channel::Sender<String>) -> Session {
    Session(glib::spawn_future_local(async move {
        if let Err(err) = run(&bindings, &activated).await {
            eprintln!("markshot: global shortcuts are unavailable: {err}");
        }
    }))
}

async fn run(bindings: &[Binding], activated: &async_channel::Sender<String>) -> ashpd::Result<()> {
    let portal = GlobalShortcuts::new().await?;
    let session = portal.create_session(Default::default()).await?;
    let shortcuts: Vec<NewShortcut> = bindings
        .iter()
        .map(|b| {
            let trigger = Accel::parse(&b.accel).map(|a| a.to_portal_trigger());
            NewShortcut::new(&b.id, &b.name).preferred_trigger(trigger.as_deref())
        })
        .collect();
    let mut pressed = portal.receive_activated().await?;
    portal
        .bind_shortcuts(&session, &shortcuts, None, BindShortcutsOptions::default())
        .await?
        .response()?;
    // Only this session's shortcuts reach us (one session per process).
    while let Some(event) = pressed.next().await {
        if activated
            .send(event.shortcut_id().to_owned())
            .await
            .is_err()
        {
            break;
        }
    }
    session.close().await
}
