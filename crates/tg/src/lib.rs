//! TDLib client runtime (ADR 0003).
//!
//! [`Runtime`] owns the process's only `td_receive` caller: a dedicated thread
//! that routes every object TDLib returns, by the `@client_id` and `@extra`
//! fields TDLib appends to it. Each [`Client`] offers exactly two interfaces:
//! [`Client::request`] for typed requests and the [`Updates`] stream returned
//! with it.
//!
//! Responses only report the outcome of a request. State changes always arrive
//! as updates, in TDLib's order, so callers never apply a response to state.

mod error;
mod route;

use std::collections::HashMap;
use std::ffi::CString;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::task::{Context, Poll};
use std::thread;
use std::time::Duration;

use futures_channel::{mpsc, oneshot};
use td_api::Function;
use td_api::enums::{AuthorizationState, Update};
use td_api::functions::GetOption;
pub use td_sys::ClientId;
use td_sys::{Receiver, Response};

pub use error::{DecodeError, TdError};
use route::Route;

/// How long one `td_receive` call blocks; also the latency of noticing shutdown.
const RECEIVE_TIMEOUT: Duration = Duration::from_secs(1);

/// Runs synchronous TDLib requests, such as `setLogVerbosityLevel` or
/// `getOption("version")`. Only functions the schema marks as "can be called
/// synchronously" are answered.
///
/// # Errors
///
/// Returns the TDLib error, or a decode error if the response does not match
/// `F::Response`.
pub fn execute<F: Function>(function: &F) -> Result<F::Response, TdError> {
    let request = encode(function, None)?;
    let response = td_sys::execute(&request).ok_or(TdError::NoResponse)?;
    decode::<F>(&response.map_err(|_| TdError::TooLarge)?)
}

/// The receive thread and the routing state shared with every [`Client`].
///
/// At most one runtime runs per process, because TDLib allows a single
/// `td_receive` caller. Dropping it stops the thread within a second;
/// requests still waiting then fail with [`TdError::Closed`].
#[derive(Debug)]
pub struct Runtime {
    shared: Arc<Shared>,
}

/// Why [`Runtime::start`] failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StartError {
    /// Another runtime still owns TDLib's receiver.
    #[error("a TDLib runtime is already running in this process")]
    AlreadyRunning,
    /// The OS refused to start the receive thread.
    #[error("cannot start the TDLib receive thread")]
    Thread(#[source] std::io::Error),
}

impl Runtime {
    /// Starts the receive thread.
    ///
    /// # Errors
    ///
    /// Fails if another runtime is running or the thread cannot be spawned.
    pub fn start() -> Result<Self, StartError> {
        let mut receiver = Receiver::take().ok_or(StartError::AlreadyRunning)?;
        let shared = Arc::new(Shared {
            running: AtomicBool::new(true),
            next_extra: AtomicU64::new(1),
            pending: Mutex::new(HashMap::new()),
            clients: Mutex::new(HashMap::new()),
            clients_changed: Condvar::new(),
            thread: Mutex::new(None),
        });
        let thread_shared = Arc::clone(&shared);
        let thread = thread::Builder::new()
            .name("tdlib-receive".to_owned())
            .spawn(move || {
                while thread_shared.wait_for_clients() {
                    if let Some(object) = receiver.receive(RECEIVE_TIMEOUT) {
                        thread_shared.dispatch(object);
                    }
                }
                thread_shared.shut_down();
            })
            .map_err(StartError::Thread)?;
        *shared.lock_thread() = Some(thread);
        Ok(Self { shared })
    }

    /// A handle that stops the receive thread from wherever quitting happens.
    #[must_use]
    pub fn stopper(&self) -> Stopper {
        Stopper(Arc::clone(&self.shared))
    }

    /// Creates a TDLib client instance and the stream of its updates.
    ///
    /// The instance starts working after its first request.
    #[must_use]
    pub fn create_client(&self) -> (Client, Updates) {
        let id = td_sys::create_client_id();
        let (sender, receiver) = mailbox();
        let overloaded = sender.overloaded.clone();
        self.shared.lock_clients().insert(id, sender);
        self.shared.clients_changed.notify_one();
        let client = Client {
            id,
            overloaded,
            shared: Arc::clone(&self.shared),
        };
        // TDLib starts an instance only on its first request (`td_create_client_id`),
        // so until then no `authorizationStateWaitTdlibParameters` comes; the answer
        // is not needed.
        drop(client.send(&GetOption {
            name: "version".to_owned(),
        }));
        (client, receiver)
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        self.shared.request_stop();
    }
}

/// Stops a [`Runtime`]'s receive thread and waits for it, so that no thread
/// is inside `td_receive` while the process exits and TDLib's statics are
/// destroyed (the crash on quit). Close the clients first.
#[derive(Debug, Clone)]
pub struct Stopper(Arc<Shared>);

impl Stopper {
    /// Blocks for up to one second while `td_receive` returns; later
    /// calls return at once. Requests still waiting fail with
    /// [`TdError::Closed`].
    pub fn stop(&self) {
        self.0.request_stop();
        let Some(thread) = self.0.lock_thread().take() else {
            return;
        };
        if thread.join().is_err() {
            tracing::error!("the TDLib receive thread panicked");
        }
    }
}

/// A handle to one TDLib client instance. Cheap to clone.
#[derive(Debug, Clone)]
pub struct Client {
    id: ClientId,
    overloaded: Arc<AtomicBool>,
    shared: Arc<Shared>,
}

impl Client {
    pub fn overloaded(&self) -> bool {
        self.overloaded.load(Ordering::Acquire)
    }

    /// The TDLib instance that owns this client's file identifiers.
    #[must_use]
    pub fn id(&self) -> ClientId {
        self.id
    }

    /// Sends `function` now and returns a future of its response.
    ///
    /// The request is sent when this is called, not when the future is first
    /// polled, so requests reach TDLib in call order.
    ///
    /// # Errors
    ///
    /// The future resolves to the TDLib error, [`TdError::Closed`] if the client
    /// or runtime closed first, or a decode error.
    pub fn request<F: Function>(
        &self,
        function: &F,
    ) -> impl Future<Output = Result<F::Response, TdError>> + Send + use<F> {
        let sent = self.send(function);
        async move {
            let response = sent?.await.map_err(|_| TdError::Closed)?;
            decode::<F>(&response.map_err(|_| TdError::TooLarge)?)
        }
    }

    fn send<F: Function>(&self, function: &F) -> Result<oneshot::Receiver<Response>, TdError> {
        let extra = self.shared.next_extra.fetch_add(1, Ordering::Relaxed);
        let request = encode(function, Some(extra))?;
        let (reply, response) = oneshot::channel();
        {
            // Checked under the pending lock, which closing and shutdown also hold,
            // so no request is registered for a client that is already gone.
            let mut pending = self.shared.lock_pending();
            let is_open = self.shared.running.load(Ordering::Acquire)
                && self.shared.lock_clients().contains_key(&self.id);
            if !is_open {
                return Err(TdError::Closed);
            }
            pending.insert(
                extra,
                Pending {
                    client: self.id,
                    reply,
                },
            );
        }
        td_sys::send(self.id, &request);
        Ok(response)
    }
}

// A stalled UI must neither exhaust memory nor stall the shared receive
// thread. On overload close only that TDLib client and rebuild its state
// from the local database. Never resume a partial stream.
const BACKLOG_LIMIT: usize = 8192;
const WIRE_BUDGET: u64 = 16 << 20;

#[derive(Debug)]
struct Mailbox {
    sender: mpsc::Sender<(Update, u64)>,
    bytes: Arc<AtomicU64>,
    overloaded: Arc<AtomicBool>,
}

/// Updates of one client, in TDLib order.
#[derive(Debug)]
pub struct Updates {
    receiver: mpsc::Receiver<(Update, u64)>,
    bytes: Arc<AtomicU64>,
}

fn mailbox() -> (Mailbox, Updates) {
    let (sender, receiver) = mpsc::channel(BACKLOG_LIMIT);
    let bytes = Arc::new(AtomicU64::new(0));
    (
        Mailbox {
            sender,
            bytes: bytes.clone(),
            overloaded: Arc::default(),
        },
        Updates { receiver, bytes },
    )
}

impl Mailbox {
    /// True exactly once if the client needs a controlled restart.
    fn push(&mut self, update: Update, wire: u64) -> bool {
        if self.overloaded.load(Ordering::Acquire) {
            return false;
        }
        let queued = self.bytes.fetch_add(wire, Ordering::Relaxed);
        // Allow one valid large object through an otherwise empty queue.
        if queued == 0 || queued.saturating_add(wire) <= WIRE_BUDGET {
            match self.sender.try_send((update, wire)) {
                Ok(()) => return false,
                Err(error) if error.is_disconnected() => {
                    self.bytes.fetch_sub(wire, Ordering::Relaxed);
                    return false;
                }
                Err(_) => {}
            }
        }
        self.bytes.fetch_sub(wire, Ordering::Relaxed);
        self.overloaded.store(true, Ordering::Release);
        true
    }

    fn finish(self, update: Update) {
        // A new Sender owns a reserved slot, even at the backlog limit.
        let _ = self.sender.clone().try_send((update, 0));
    }
}

impl futures_core::Stream for Updates {
    type Item = Update;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Update>> {
        Pin::new(&mut self.receiver).poll_next(cx).map(|item| {
            item.map(|(update, wire)| {
                self.bytes.fetch_sub(wire, Ordering::Relaxed);
                update
            })
        })
    }
}

/// Lock order: `pending` before `clients`.
#[derive(Debug)]
struct Shared {
    running: AtomicBool,
    next_extra: AtomicU64,
    pending: Mutex<HashMap<u64, Pending>>,
    /// Open clients; a client is removed once TDLib reports it closed.
    clients: Mutex<HashMap<ClientId, Mailbox>>,
    clients_changed: Condvar,
    /// The receive thread, until a [`Stopper`] joins it.
    thread: Mutex<Option<thread::JoinHandle<()>>>,
}

#[derive(Debug)]
struct Pending {
    client: ClientId,
    reply: oneshot::Sender<Response>,
}

impl Shared {
    fn request_stop(&self) {
        // Serialize with the receiver entering the condition wait.
        let _clients = self.lock_clients();
        self.running.store(false, Ordering::Release);
        self.clients_changed.notify_one();
    }

    fn wait_for_clients(&self) -> bool {
        // TDLib's final Closed update arrives after the native client is released.
        let _clients = self
            .clients_changed
            .wait_while(self.lock_clients(), |clients| {
                clients.is_empty() && self.running.load(Ordering::Acquire)
            })
            .expect("client lock poisoned");
        self.running.load(Ordering::Acquire)
    }

    fn lock_thread(&self) -> std::sync::MutexGuard<'_, Option<thread::JoinHandle<()>>> {
        self.thread.lock().expect("receive-thread lock poisoned")
    }

    fn lock_pending(&self) -> std::sync::MutexGuard<'_, HashMap<u64, Pending>> {
        self.pending.lock().expect("pending-request lock poisoned")
    }

    fn lock_clients(&self) -> std::sync::MutexGuard<'_, HashMap<ClientId, Mailbox>> {
        self.clients.lock().expect("client lock poisoned")
    }

    /// Routes one object from `td_receive`.
    fn dispatch(&self, object: Response) {
        let route = match &object {
            Ok(json) => Route::of(json),
            Err(error) => {
                tracing::warn!("TDLib object exceeded the response size limit");
                Route::from_tail(error.routing_suffix())
            }
        };
        let Some(route) = route else {
            tracing::warn!("dropping TDLib object without @client_id");
            return;
        };
        match route.extra {
            Some(extra) => self.respond(extra, object),
            None => {
                if let Ok(json) = object {
                    self.update(route.client, &json);
                }
            }
        }
    }

    fn respond(&self, extra: u64, object: Response) {
        let pending = self.lock_pending().remove(&extra);
        match pending {
            // A send error means the caller dropped its future; nothing to do.
            Some(pending) => drop(pending.reply.send(object)),
            None => tracing::debug!(extra, "response to an unknown request"),
        }
    }

    fn update(&self, client: ClientId, object: &str) {
        let update = match serde_json::from_str::<Update>(object) {
            Ok(update) => update,
            Err(error) => {
                tracing::warn!(
                    error = %DecodeError::from(&error),
                    "dropping undecodable update"
                );
                return;
            }
        };
        let is_closed = matches!(
            &update,
            Update::AuthorizationState(state)
                if matches!(*state.authorization_state, AuthorizationState::Closed(_))
        );
        if is_closed {
            let mut pending = self.lock_pending();
            let mut clients = self.lock_clients();
            if let Some(sender) = clients.remove(&client) {
                sender.finish(update);
            }
            pending.retain(|_, pending| pending.client != client);
        } else {
            let restart = self
                .lock_clients()
                .get_mut(&client)
                .is_some_and(|queue| queue.push(update, object.len() as u64));
            if restart {
                tracing::warn!("update backlog full; resynchronizing this client");
                td_sys::send(client, c"{\"@type\":\"close\"}");
            }
        }
    }

    /// Fails every waiting request and ends every update stream.
    fn shut_down(&self) {
        let mut pending = self.lock_pending();
        pending.clear();
        self.lock_clients().clear();
    }
}

/// Serializes `function`, adding `@extra` for requests that expect a routed reply.
fn encode<F: Function>(function: &F, extra: Option<u64>) -> Result<CString, TdError> {
    let json = serde_json::to_string(function).map_err(|_| TdError::Encode(F::NAME))?;
    let json = match (extra, json.strip_prefix('{')) {
        // Every function serializes as `{"@type":...}`, so a field always follows.
        (Some(extra), Some(fields)) => format!("{{\"@extra\":{extra},{fields}"),
        (Some(_), None) => return Err(TdError::Encode(F::NAME)),
        (None, _) => json,
    };
    // serde_json escapes NUL, so this only fails on a serializer bug.
    CString::new(json).map_err(|_| TdError::Encode(F::NAME))
}

fn decode<F: Function>(response: &str) -> Result<F::Response, TdError> {
    if route::type_name(response) == "error" {
        return Err(TdError::from_error_object(response));
    }
    serde_json::from_str(response).map_err(|error| TdError::Decode {
        function: F::NAME,
        error: DecodeError::from(&error),
    })
}

const _: fn() = || {
    fn send_sync<T: Send + Sync>() {}
    send_sync::<Runtime>();
    send_sync::<Client>();
    send_sync::<TdError>();
    fn send<T: Send>() {}
    send::<Updates>();
};

#[cfg(test)]
mod tests {
    use super::*;
    use futures::{FutureExt as _, StreamExt as _};
    use td_api::enums::OptionValue;

    #[test]
    #[ignore = "offline shutdown timing probe"]
    fn close_last_client_then_stop_receiver() {
        let runtime = Runtime::start().expect("receive runtime");
        for _ in 0..2 {
            let (client, mut updates) = runtime.create_client();
            futures::executor::block_on(async {
                client
                    .request(&td_api::functions::Close {})
                    .await
                    .expect("close client");
                while updates.next().await.is_some() {}
            });
        }
        thread::sleep(Duration::from_millis(50));
        let start = std::time::Instant::now();
        runtime.stopper().stop();
        println!("last client closed to receiver stop: {:?}", start.elapsed());
    }

    #[test]
    fn a_full_mailbox_requests_exactly_one_resync_and_keeps_close() {
        let (mut queue, mut updates) = mailbox();
        let event = || {
            serde_json::from_str::<Update>(r#"{"@type":"updateOption","name":"seq","value":{"@type":"optionValueInteger","value":"1"}}"#).unwrap()
        };
        assert!(!queue.push(event(), WIRE_BUDGET));
        assert!(queue.push(event(), 1));
        assert!(!queue.push(event(), 1));
        queue.finish(serde_json::from_str(r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateClosed"}}"#).unwrap());
        assert!(updates.next().now_or_never().unwrap().is_some());
        assert_eq!(updates.bytes.load(Ordering::Relaxed), 0);
        check_closed(&mut updates);
    }

    #[test]
    fn stalled_account_keeps_order_without_delaying_another_reply_or_close() {
        let (done, finished) = std::sync::mpsc::channel();
        thread::spawn(move || {
            dispatch_with_a_stalled_account();
            done.send(()).unwrap();
        });
        finished
            .recv_timeout(Duration::from_secs(5))
            .expect("routing failed or waited for the stalled account");
    }

    fn dispatch_with_a_stalled_account() {
        let (slow, slow_updates) = mailbox();
        let (other, mut other_updates) = mailbox();
        let (reply, response) = oneshot::channel();
        let (pending_at_close, canceled) = oneshot::channel();
        let shared = Shared {
            running: AtomicBool::new(true),
            next_extra: AtomicU64::new(3),
            pending: Mutex::new(HashMap::from([
                (
                    1,
                    Pending {
                        client: ClientId(2),
                        reply,
                    },
                ),
                (
                    2,
                    Pending {
                        client: ClientId(2),
                        reply: pending_at_close,
                    },
                ),
            ])),
            clients: Mutex::new(HashMap::from([(ClientId(1), slow), (ClientId(2), other)])),
            clients_changed: Condvar::new(),
            thread: Mutex::new(None),
        };
        let close = |client| {
            shared.dispatch(Ok(format!(
                r#"{{"@type":"updateAuthorizationState","authorization_state":{{"@type":"authorizationStateClosed"}},"@client_id":{client}}}"#
            )));
        };
        const BACKLOG: i64 = 8192;
        for value in 0..BACKLOG {
            shared.dispatch(Ok(format!(
                r#"{{"@type":"updateOption","name":"sequence","value":{{"@type":"optionValueInteger","value":"{value}"}},"@client_id":1}}"#
            )));
        }
        let reply_json = r#"{"@type":"ok","@extra":1,"@client_id":2}"#;
        shared.dispatch(Ok(reply_json.to_owned()));
        close(2);

        assert_eq!(
            response.now_or_never().unwrap().unwrap().unwrap(),
            reply_json
        );
        assert!(canceled.now_or_never().unwrap().is_err());
        check_closed(&mut other_updates);

        close(1);
        let mut updates = slow_updates;
        for expected in 0..BACKLOG {
            let Some(Update::Option(update)) = updates.next().now_or_never().unwrap() else {
                panic!("missing update {expected}");
            };
            let OptionValue::Integer(value) = *update.value else {
                panic!("unexpected update at {expected}");
            };
            assert_eq!(value.value, expected);
        }
        check_closed(&mut updates);
    }

    fn check_closed(updates: &mut Updates) {
        assert!(matches!(
            updates.next().now_or_never(),
            Some(Some(Update::AuthorizationState(state)))
                if matches!(*state.authorization_state, AuthorizationState::Closed(_))
        ));
        assert!(matches!(updates.next().now_or_never(), Some(None)));
    }
}
