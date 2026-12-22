//! The TDLib clients' lifecycle, one per account: updates into the
//! account's store, parameters when TDLib asks, and a new client after the
//! old one closed (log out of the only account, or QR login switching to a
//! phone number). An account that logs out while others stay is removed.

mod recovery;

use std::path::PathBuf;
use std::rc::Rc;

use features::accounts::Start;
use features::lang::tr;
use features::{AccountId, Accounts, Store};
use futures::{SinkExt as _, Stream as _, StreamExt as _};
use gpui::{App, AppContext as _, AsyncApp, Entity, WeakEntity};
use i18n::key;
use model::proxies::Proxy;
use model::{Event, Parameters, Session, auth};

use crate::{desktop, notifications::AccountNotifications, paths, shutdown};

/// What every client of this run needs.
struct Connection {
    runtime: tg::Runtime,
    recovery_dialogs: futures::lock::Mutex<()>,
    /// The first account's; the others differ in their directories.
    parameters: Parameters,
    data: PathBuf,
    proxy: Option<Proxy>,
}

impl Connection {
    /// `id`'s own database, files and language packs.
    fn parameters(&self, id: AccountId) -> Parameters {
        let dir = paths::account_dir(&self.data, id.0);
        if let Err(error) = paths::create_private(&dir) {
            tracing::error!(%error, account = id.0, "cannot create an account's directory");
        }
        let path = |name: &str| dir.join(name).to_string_lossy().into_owned();
        Parameters {
            database_directory: path(paths::DATABASE_DIR),
            files_directory: path(paths::FILES_DIR),
            language_pack_database: path(paths::LANGUAGE_PACKS),
            ..self.parameters.clone()
        }
    }
}

/// One account's client: what its updates feed and what it was started with.
struct Client {
    id: AccountId,
    store: Entity<Store>,
    parameters: Rc<Parameters>,
    accounts: WeakEntity<Accounts>,
    connection: Rc<Connection>,
}

/// Starts a client for each remembered account and returns them, the
/// remembered one shown.
pub(crate) fn start(
    runtime: tg::Runtime,
    parameters: Parameters,
    data: PathBuf,
    proxy: Option<Proxy>,
    cx: &mut App,
) -> Entity<Accounts> {
    shutdown::set_stopper(cx, runtime.stopper());
    let connection = Rc::new(Connection {
        runtime,
        recovery_dialogs: futures::lock::Mutex::new(()),
        parameters,
        data,
        proxy,
    });
    let start: Start = {
        let connection = connection.clone();
        Rc::new(move |id, accounts, cx| start_account(&connection, id, accounts, cx))
    };
    let (list, active) = features::settings::accounts(cx);
    let accounts = cx.new(|_| Accounts::new(Some(start)));
    for id in list.into_iter().map(AccountId) {
        let store = start_account(&connection, id, accounts.downgrade(), cx);
        accounts.update(cx, |accounts, cx| accounts.insert(id, store, cx));
    }
    accounts.update(cx, |accounts, cx| accounts.activate(AccountId(active), cx));
    accounts
}

fn start_account(
    connection: &Rc<Connection>,
    id: AccountId,
    accounts: WeakEntity<Accounts>,
    cx: &mut App,
) -> Entity<Store> {
    let parameters = Rc::new(connection.parameters(id));
    let (client, updates) = connection.runtime.create_client();
    let environment = parameters.environment;
    let store = cx.new(|_| Store::new(session(&parameters, client.clone()), environment));
    let (closed_sender, closed) = shutdown::closed_signal();
    shutdown::set_client(cx, id.0, client, closed);
    let client = Client {
        id,
        store: store.clone(),
        parameters,
        accounts,
        connection: connection.clone(),
    };
    pump(Rc::new(client), updates, closed_sender, cx);
    store
}

/// Applies the client's events until its updates end, then starts the next
/// client, unless the app is quitting or the account is gone.
fn pump(
    client: Rc<Client>,
    updates: tg::Updates,
    closed_sender: futures::channel::oneshot::Sender<()>,
    cx: &mut App,
) {
    let (mut sender, mut batches) = futures::channel::mpsc::channel(2);
    cx.background_executor()
        .spawn(async move {
            let mut events = std::pin::pin!(model::events(updates).ready_chunks(32));
            while let Some(batch) = events.next().await {
                if sender.send(batch).await.is_err() {
                    break;
                }
            }
        })
        .detach();
    cx.spawn(async move |cx| {
        let session = client
            .store
            .read_with(cx, |store, _| store.session().clone());
        let mut configured = false;
        let mut migration = None;
        let mut archive_keys = None;
        let mut was_signed_in = false;
        let mut notifications = AccountNotifications::default();
        // Never log events: they carry message text.
        let mut failed = false;
        while let Some(batch) = batches.next().await {
            for event in batch {
                // Keep draining until the receiver confirms TDLib actually closed.
                if failed {
                    continue;
                }
                if let Event::GenerateRound(generation) = event {
                    let session = session.clone();
                    cx.background_executor()
                        .spawn(async move {
                            session.generate_round(generation).await;
                        })
                        .detach();
                    continue;
                }
                if !configured && matches!(event, Event::Auth(auth::State::WaitParameters)) {
                    let parameters = (*client.parameters).clone();
                    let opening = session.clone();
                    let proxy = client
                        .connection
                        .proxy
                        .as_ref()
                        .map(|proxy| session.prepare_managed_proxy(proxy));
                    let database = match recovery::open(
                        client.id.0,
                        parameters,
                        opening,
                        &client.connection.recovery_dialogs,
                        cx,
                    )
                    .await
                    {
                        Ok(Some(database)) => database,
                        Ok(None) => {
                            failed = true;
                            continue;
                        }
                        Err(error) => {
                            if error.is::<crate::database::LegacyUnavailable>() {
                                startup_error(
                                    cx,
                                    "Cannot access the original profile credential",
                                    "Unlock or restore the original system credential store and reopen OxiGram. Your profile has not been reset. Do not delete it.",
                                )
                                .await;
                            } else {
                                database_error(cx).await;
                            }
                            failed = true;
                            continue;
                        }
                    };
                    if let Some(proxy) = proxy
                        && proxy.await.is_err()
                    {
                        let (title, detail) = cx.update(|cx| {
                            (
                                tr(cx, key::oxigram_proxy_setup_failed),
                                tr(cx, key::oxigram_proxy_setup_detail),
                            )
                        });
                        startup_error(cx, &title, &detail).await;
                        failed = true;
                        continue;
                    }
                    configured = true;
                    archive_keys = Some(database.0.archive_keys());
                    migration = Some(database);
                    cx.update(|cx| features::lang::load(&session, cx));
                }
                if matches!(event, Event::Auth(auth::State::Ready))
                    && let Some((db, rekey)) = migration.take()
                {
                    let session = session.clone();
                    if cx
                        .background_executor()
                        .spawn(async move { db.finish(&session, rekey).await })
                        .await
                        .is_err()
                    {
                        database_error(cx).await;
                        failed = true;
                        continue;
                    }
                }
                if let Event::Me(owner) = &event
                    && owner.0 > 0
                    && let Some(keys) = &archive_keys
                {
                    let mut key = [0; 32];
                    keys.expand(&owner.0.to_le_bytes(), &mut key)
                        .expect("32 bytes fit HKDF");
                    let directory = paths::account_dir(&client.connection.data, client.id.0);
                    Store::load_deleted_archive(&client.store, directory, *owner, key, cx).await;
                }
                if matches!(event, Event::Auth(auth::State::LoggingOut)) {
                    let closing = session.clone();
                    cx.background_executor()
                        .spawn(async move { closing.discard_rounds_on_logout() })
                        .await;
                }
                was_signed_in |= matches!(event, Event::Auth(auth::State::Ready));
                cx.update(|cx| {
                    if matches!(event, Event::Auth(auth::State::LoggingOut)) {
                        features::settings::forget_searches(client.id.0, cx);
                    }
                    if notification_event(&event) {
                        let settings = features::notification_settings(cx);
                        let foreground = settings.desktop
                            && client
                                .accounts
                                .upgrade()
                                .is_some_and(|accounts| accounts.read(cx).active_id() == client.id)
                            && desktop::visible_window(cx).is_some();
                        notifications.update(
                            &event,
                            client.store.read(cx).state(),
                            settings,
                            foreground,
                        );
                    }
                    client.store.update(cx, |store, cx| store.apply(event, cx));
                });
            }
            // Yield between bursts even if the producer is still ahead.
            if batches.size_hint().0 > 0 {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(1))
                    .await;
            }
        }
        if let Some(write) = client
            .store
            .update(cx, |store, _| store.finish_deleted_archive())
        {
            write.await;
        }
        closed_sender.send(()).ok();
        cx.update(|cx| closed(&client, was_signed_in && !session.overloaded(), cx));
    })
    .detach();
}

fn notification_event(event: &Event) -> bool {
    use model::chats::Change;
    matches!(
        event,
        Event::DesktopNotifications(_)
            | Event::DesktopReactionSettings(_)
            | Event::Auth(
                auth::State::Ready
                    | auth::State::LoggingOut
                    | auth::State::Closing
                    | auth::State::Closed
            )
            | Event::Chats(
                Change::ReadInbox { .. }
                    | Change::Mentions { .. }
                    | Change::MentionRead { .. }
                    | Change::MessageReactions { .. }
                    | Change::Reactions { .. }
            )
    )
}

/// After a client's updates ended: an account given up before it signed in
/// is gone, one that logged out leaves the others, the only one restarts.
fn closed(client: &Rc<Client>, was_signed_in: bool, cx: &mut App) {
    if shutdown::is_quitting(cx) {
        return;
    }
    let Some(accounts) = client.accounts.upgrade() else {
        return;
    };
    let (is_listed, count) = {
        let accounts = accounts.read(cx);
        (accounts.contains(client.id), accounts.list().len())
    };
    if !is_listed || (was_signed_in && count > 1) {
        tracing::info!(
            account = client.id.0,
            "TDLib client closed; account removed"
        );
        shutdown::remove_client(cx, client.id.0);
        accounts.update(cx, |accounts, cx| accounts.remove(client.id, cx));
        return;
    }
    if was_signed_in {
        features::settings::forget_searches(client.id.0, cx);
    }
    restart(client, cx);
}

fn session(parameters: &Parameters, client: tg::Client) -> Session {
    Session::new(client)
        .with_views(parameters.views)
        .with_round_outbox(
            std::path::Path::new(&parameters.database_directory).with_file_name("round-outbox"),
        )
}

fn restart(client: &Rc<Client>, cx: &mut App) {
    tracing::info!(
        account = client.id.0,
        "TDLib client closed; starting a new one"
    );
    let (tdlib, updates) = client.connection.runtime.create_client();
    client.store.update(cx, |store, cx| {
        store.replace_session(session(&client.parameters, tdlib.clone()), cx)
    });
    let (closed_sender, closed) = shutdown::closed_signal();
    shutdown::set_client(cx, client.id.0, tdlib, closed);
    pump(client.clone(), updates, closed_sender, cx);
}

async fn database_error(cx: &mut AsyncApp) {
    startup_error(
        cx,
        "OxiGram cannot unlock the local database",
        "Restore the original database-key file in the account folder and check its permissions. For older profiles, see the migration instructions in docs/build.md.",
    ).await;
}

async fn startup_error(cx: &mut AsyncApp, title: &str, detail: &str) {
    tracing::error!("{title}");
    if let Some(window) = cx.update(desktop::visible_window)
        && let Ok(prompt) = window.update(cx, |_, window, cx| {
            window.prompt(
                gpui::PromptLevel::Critical,
                title,
                Some(detail),
                &[gpui::PromptButton::ok("Quit")],
                cx,
            )
        })
    {
        let _ = prompt.await;
    }
    cx.update(shutdown::quit);
}

/// The desktop may recreate its window while the proxy keeps running.
pub(crate) fn watch_proxy(proxy: crate::tg_ws_proxy::RunningProxy, cx: &mut App) {
    const INTERVAL: std::time::Duration = std::time::Duration::from_secs(2);
    shutdown::set_proxy(cx, proxy);
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(INTERVAL).await;
            let status = cx.update(|cx| {
                if shutdown::is_quitting(cx) {
                    return None;
                }
                shutdown::proxy_status(cx)
            });
            match status {
                None => return,
                Some(Ok(None)) => continue,
                Some(Ok(Some(status))) => tracing::warn!(%status, "local Telegram proxy stopped"),
                Some(Err(error)) => {
                    tracing::warn!(kind = ?error.kind(), "cannot monitor local Telegram proxy")
                }
            }
            break;
        }
        if let Some(proxy) = cx.update(shutdown::take_proxy) {
            cx.background_executor()
                .spawn(async move { drop(proxy) })
                .await;
        }
        desktop::proxy_stopped(cx).await;
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use features::store::Forwarding;
    use futures::executor::block_on;
    use model::{ChatId, Environment, MessageId, UserId};

    #[gpui::test]
    fn reusing_a_slot_discards_the_previous_session(cx: &mut gpui::TestAppContext) {
        let _receiver = crate::TDLIB_TEST.lock().unwrap();
        let runtime = tg::Runtime::start().unwrap();
        // Allocate real client IDs, without parameters or a login.
        let new_session = || {
            let (client, mut updates) = runtime.create_client();
            block_on(client.request(&td_api::functions::Close {})).unwrap();
            block_on(async { while updates.next().await.is_some() {} });
            Session::new(client)
        };
        let first = new_session();
        let second = new_session();
        runtime.stopper().stop();
        let old_id = first.client_id();
        cx.update(|cx| {
            let chat = ChatId(1);
            let store = cx.new(|_| Store::new(first, Environment::Test));
            store.update(cx, |store, cx| {
                store.apply(Event::Me(UserId(1)), cx);
                store.set_forwarding(
                    chat,
                    Forwarding {
                        from: chat,
                        messages: vec![MessageId(1)],
                        title: String::new(),
                        text: String::new(),
                    },
                    cx,
                );
                assert!(store.has_forwarding(chat));
                store.replace_session(second, cx);
                assert_ne!(store.session().client_id(), old_id);
                assert_eq!(store.state().me, None);
                assert!(!store.has_forwarding(chat));
            });
        });
    }
}
