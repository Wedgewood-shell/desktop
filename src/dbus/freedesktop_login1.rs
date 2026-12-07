use std::os::fd::OwnedFd;

use futures_util::StreamExt;
use zbus::fdo;
use zbus::names::InterfaceName;

pub enum Login1ToNiri {
    LidClosedChanged(bool),
    /// A sleep delay inhibitor: niri holds it until the session is locked before sleep.
    SleepInhibitor(OwnedFd),
    /// `PrepareForSleep`: true before sleep, false after waking.
    PrepareForSleep(bool),
}

/// Takes a delay inhibitor so that sleep waits (up to logind's `InhibitDelayMaxSec`) for niri.
async fn take_sleep_inhibitor(conn: &zbus::Connection) -> zbus::Result<OwnedFd> {
    let reply = conn
        .call_method(
            Some("org.freedesktop.login1"),
            "/org/freedesktop/login1",
            Some("org.freedesktop.login1.Manager"),
            "Inhibit",
            &("sleep", "niri", "Lock the session before sleep", "delay"),
        )
        .await?;
    let fd: zbus::zvariant::OwnedFd = reply.body().deserialize()?;
    Ok(fd.into())
}

async fn watch_sleep(conn: zbus::Connection, to_niri: calloop::channel::Sender<Login1ToNiri>) {
    let proxy = zbus::Proxy::new(
        &conn,
        "org.freedesktop.login1",
        "/org/freedesktop/login1",
        "org.freedesktop.login1.Manager",
    )
    .await;
    let proxy = match proxy {
        Ok(x) => x,
        Err(err) => {
            warn!("error creating the login1 Manager proxy: {err:?}");
            return;
        }
    };
    // Subscribe before taking the inhibitor, so that no sleep is missed in between.
    let mut signals = match proxy.receive_signal("PrepareForSleep").await {
        Ok(x) => x,
        Err(err) => {
            warn!("error subscribing to PrepareForSleep: {err:?}");
            return;
        }
    };

    let send_inhibitor = || async {
        match take_sleep_inhibitor(&conn).await {
            Ok(fd) => to_niri.send(Login1ToNiri::SleepInhibitor(fd)).is_ok(),
            Err(err) => {
                warn!("error taking the sleep inhibitor: {err:?}");
                true
            }
        }
    };
    if !send_inhibitor().await {
        return;
    }

    while let Some(msg) = signals.next().await {
        let start: bool = match msg.body().deserialize() {
            Ok(x) => x,
            Err(err) => {
                warn!("error parsing PrepareForSleep: {err:?}");
                continue;
            }
        };
        if to_niri.send(Login1ToNiri::PrepareForSleep(start)).is_err() {
            return;
        }
        // Take a fresh inhibitor for the next sleep.
        if !start && !send_inhibitor().await {
            return;
        }
    }
}

pub fn start(
    to_niri: calloop::channel::Sender<Login1ToNiri>,
    lock_before_sleep: bool,
) -> anyhow::Result<zbus::blocking::Connection> {
    let conn = zbus::blocking::Connection::system()?;

    if lock_before_sleep {
        let future = watch_sleep(conn.inner().clone(), to_niri.clone());
        conn.inner()
            .executor()
            .spawn(future, "lock before sleep")
            .detach();
    }

    let async_conn = conn.inner().clone();
    let future = async move {
        let proxy = fdo::PropertiesProxy::new(
            &async_conn,
            "org.freedesktop.login1",
            "/org/freedesktop/login1",
        )
        .await;
        let proxy = match proxy {
            Ok(x) => x,
            Err(err) => {
                warn!("error creating PropertiesProxy: {err:?}");
                return;
            }
        };

        let mut props_changed = match proxy.receive_properties_changed().await {
            Ok(x) => x,
            Err(err) => {
                warn!("error subscribing to PropertiesChanged: {err:?}");
                return;
            }
        };

        let props = proxy
            .get_all(InterfaceName::try_from("org.freedesktop.login1.Manager").unwrap())
            .await;
        let mut props = match props {
            Ok(x) => x,
            Err(err) => {
                warn!("error receiving initial properties: {err:?}");
                return;
            }
        };

        trace!("initial properties: {props:?}");

        let mut lid_closed = props
            .remove("LidClosed")
            .and_then(|value| bool::try_from(value).ok())
            .unwrap_or_default();

        if let Err(err) = to_niri.send(Login1ToNiri::LidClosedChanged(lid_closed)) {
            warn!("error sending initial lid state to niri: {err:?}");
            return;
        };

        while let Some(signal) = props_changed.next().await {
            let args = match signal.args() {
                Ok(args) => args,
                Err(err) => {
                    warn!("error parsing PropertiesChanged args: {err:?}");
                    return;
                }
            };

            let mut new_lid_closed = lid_closed;
            let mut changed = false;
            for (name, value) in args.changed_properties() {
                trace!("changed property: {name} => {value:?}");
                if *name != "LidClosed" {
                    continue;
                }

                new_lid_closed = bool::try_from(value).unwrap_or(new_lid_closed);
                changed = true;
            }

            if !changed {
                continue;
            }

            if new_lid_closed == lid_closed {
                continue;
            }

            lid_closed = new_lid_closed;
            if let Err(err) = to_niri.send(Login1ToNiri::LidClosedChanged(lid_closed)) {
                warn!("error sending message to niri: {err:?}");
                return;
            };
        }
    };

    let task = conn
        .inner()
        .executor()
        .spawn(future, "monitor login1 property changes");
    task.detach();

    Ok(conn)
}
