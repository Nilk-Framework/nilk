//! Mutations: changes sent to a server ([`use_mutation`]), with callbacks
//! to invalidate the queries they change and for optimistic updates.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use nilk::{Signal, TaskHandle, create_effect, on_cleanup, use_hook};
use serde::Serialize;

use crate::client::QueryClient;
use crate::events::CacheEvent;
use crate::key::QueryKey;
use crate::options::{BoxFuture, NetworkMode, Retry, RetryDelay};
use crate::use_query_client;

// ---------------------------------------------------------------------------
// Options

/// Options shared by many mutations: the client's defaults
/// ([`QueryClient::default_mutation_options`]), defaults for mutation keys
/// with a prefix ([`QueryClient::set_mutation_defaults`]), and the untyped
/// part of one mutation's options. A field left `None` comes from the
/// level below.
#[derive(Clone, Debug, Default)]
pub struct MutationDefaults {
    pub retry: Option<Retry>,
    pub retry_delay: Option<RetryDelay>,
    pub gc_time: Option<Duration>,
    pub network_mode: Option<NetworkMode>,
}

impl MutationDefaults {
    pub fn new() -> MutationDefaults {
        MutationDefaults::default()
    }

    /// How a failed mutation is tried again (default [`Retry::Never`]: a
    /// mutation changes something, so it's only repeated when asked).
    pub fn retry(mut self, r: Retry) -> Self {
        self.retry = Some(r);
        self
    }

    /// How long to wait between retries (default exponential, 1 s to 30 s).
    pub fn retry_delay(mut self, d: RetryDelay) -> Self {
        self.retry_delay = Some(d);
        self
    }

    /// How long a finished mutation that no component shows stays in the
    /// cache, for [`use_mutation_state`] (default 5 minutes).
    pub fn gc_time(mut self, d: Duration) -> Self {
        self.gc_time = Some(d);
        self
    }

    /// Whether the mutation waits for the network (default
    /// [`NetworkMode::Online`]: a mutation started offline is paused, after
    /// `on_mutate`, and sent when the device reconnects; mutations in a
    /// scope stay in order).
    pub fn network_mode(mut self, mode: NetworkMode) -> Self {
        self.network_mode = Some(mode);
        self
    }

    pub(crate) fn or(&self, below: &MutationDefaults) -> MutationDefaults {
        MutationDefaults {
            retry: self.retry.clone().or_else(|| below.retry.clone()),
            retry_delay: self
                .retry_delay
                .clone()
                .or_else(|| below.retry_delay.clone()),
            gc_time: self.gc_time.or(below.gc_time),
            network_mode: self.network_mode.or(below.network_mode),
        }
    }

    fn resolve(&self) -> MutationConfig {
        MutationConfig {
            retry: self.retry.clone().unwrap_or(Retry::Never),
            retry_delay: self.retry_delay.clone().unwrap_or(RetryDelay::Exponential {
                base: Duration::from_secs(1),
                max: Duration::from_secs(30),
            }),
            gc_time: self.gc_time.unwrap_or(Duration::from_secs(5 * 60)),
            network_mode: self.network_mode.unwrap_or_default(),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct MutationConfig {
    retry: Retry,
    retry_delay: RetryDelay,
    gc_time: Duration,
    network_mode: NetworkMode,
}

type MutateFn<V, T, E> = Rc<dyn Fn(V) -> BoxFuture<Result<T, E>>>;
type OnSuccess<V, T, C> = Rc<dyn Fn(&T, &V, &C)>;
type OnError<V, E, C> = Rc<dyn Fn(&E, &V, &C)>;
type OnSettled<V, T, E, C> = Rc<dyn Fn(Result<&T, &E>, &V, &C)>;

/// Everything about a mutation: how to send it, its callbacks and its
/// options. Make one with [`mutation_options`] and pass it to
/// [`use_mutation_with`].
///
/// `C` is the context [`on_mutate`](Self::on_mutate) returns, which the
/// other callbacks are given: for an optimistic update, the data from
/// before it, to roll back to.
pub struct MutationOptions<V, T, E, C = ()> {
    mutate: MutateFn<V, T, E>,
    key: Option<QueryKey>,
    scope: Option<String>,
    defaults: MutationDefaults,
    on_mutate: Rc<dyn Fn(&V) -> C>,
    on_success: Option<OnSuccess<V, T, C>>,
    on_error: Option<OnError<V, E, C>>,
    on_settled: Option<OnSettled<V, T, E, C>>,
}

impl<V, T, E, C> Clone for MutationOptions<V, T, E, C> {
    fn clone(&self) -> Self {
        MutationOptions {
            mutate: self.mutate.clone(),
            key: self.key.clone(),
            scope: self.scope.clone(),
            defaults: self.defaults.clone(),
            on_mutate: self.on_mutate.clone(),
            on_success: self.on_success.clone(),
            on_error: self.on_error.clone(),
            on_settled: self.on_settled.clone(),
        }
    }
}

/// The options of a mutation that `mutate(variables)` sends. The future
/// runs on the task pool; it's called again for each retry, with a clone
/// of the variables.
///
/// ```ignore
/// let add = use_mutation_with(
///     mutation_options(|note: NewNote| async move {
///         nilk_http::post(&format!("{API}/notes")).json(&note).send().await?
///             .error_for_status()?.json::<Note>()
///     })
///     .on_success(move |_, _, _| client.invalidate("notes")),
/// );
/// ```
pub fn mutation_options<V, T, E, Fut>(
    mutate: impl Fn(V) -> Fut + 'static,
) -> MutationOptions<V, T, E, ()>
where
    V: 'static,
    T: 'static,
    E: 'static,
    Fut: Future<Output = Result<T, E>> + Send + 'static,
{
    MutationOptions {
        mutate: Rc::new(move |v| Box::pin(mutate(v))),
        key: None,
        scope: None,
        defaults: MutationDefaults::default(),
        on_mutate: Rc::new(|_| ()),
        on_success: None,
        on_error: None,
        on_settled: None,
    }
}

impl<V: 'static, T: 'static, E: 'static> MutationOptions<V, T, E, ()> {
    /// Called with the variables when the mutation is started, before it
    /// is sent: update the cache optimistically here, and return what
    /// [`on_error`](Self::on_error) needs to undo it. The other callbacks
    /// are given what it returns.
    ///
    /// ```ignore
    /// .on_mutate(move |note: &NewNote| {
    ///     client.cancel_queries("notes");
    ///     let before = client.get_query_data::<Vec<Note>>("notes");
    ///     client.update_query_data("notes", |old: Option<&Vec<Note>>| {
    ///         Some(old.cloned().unwrap_or_default().into_iter().chain([note.draft()]).collect())
    ///     });
    ///     before
    /// })
    /// .on_error(move |_, _, before| {
    ///     if let Some(before) = before { client.set_query_data("notes", before.clone()) }
    /// })
    /// .on_settled(move |_, _, _| client.invalidate("notes"))
    /// ```
    pub fn on_mutate<C: 'static>(
        self,
        f: impl Fn(&V) -> C + 'static,
    ) -> MutationOptions<V, T, E, C> {
        MutationOptions {
            mutate: self.mutate,
            key: self.key,
            scope: self.scope,
            defaults: self.defaults,
            on_mutate: Rc::new(f),
            on_success: self
                .on_success
                .map(|f| -> OnSuccess<V, T, C> { Rc::new(move |t, v, _| f(t, v, &())) }),
            on_error: self
                .on_error
                .map(|f| -> OnError<V, E, C> { Rc::new(move |e, v, _| f(e, v, &())) }),
            on_settled: self
                .on_settled
                .map(|f| -> OnSettled<V, T, E, C> { Rc::new(move |r, v, _| f(r, v, &())) }),
        }
    }
}

impl<V, T, E, C> MutationOptions<V, T, E, C> {
    /// A key naming the mutation, for [`MutationFilters`],
    /// [`use_mutation_state`] and [`QueryClient::set_mutation_defaults`].
    pub fn mutation_key(mut self, key: impl Serialize) -> Self {
        self.key = Some(QueryKey::new(key));
        self
    }

    /// Mutations with the same scope run one at a time, in the order they
    /// were started; a mutation waiting for its turn
    /// [`is_paused`](Mutation::is_paused). Its `on_mutate` runs at once.
    pub fn scope(mut self, id: impl Into<String>) -> Self {
        self.scope = Some(id.into());
        self
    }

    /// See [`MutationDefaults::retry`].
    pub fn retry(mut self, r: Retry) -> Self {
        self.defaults.retry = Some(r);
        self
    }

    /// See [`MutationDefaults::retry_delay`].
    pub fn retry_delay(mut self, d: RetryDelay) -> Self {
        self.defaults.retry_delay = Some(d);
        self
    }

    /// See [`MutationDefaults::gc_time`].
    pub fn gc_time(mut self, d: Duration) -> Self {
        self.defaults.gc_time = Some(d);
        self
    }

    /// See [`MutationDefaults::network_mode`].
    pub fn network_mode(mut self, mode: NetworkMode) -> Self {
        self.defaults.network_mode = Some(mode);
        self
    }

    /// Called with the data, the variables and the context when the
    /// mutation succeeds: invalidate the queries it changed here. It runs
    /// even if the component that started the mutation is gone, and while
    /// it runs the mutation still counts as pending.
    pub fn on_success(mut self, f: impl Fn(&T, &V, &C) + 'static) -> Self {
        self.on_success = Some(Rc::new(f));
        self
    }

    /// Called with the error, the variables and the context when the
    /// mutation fails after its retries: roll an optimistic update back
    /// here.
    pub fn on_error(mut self, f: impl Fn(&E, &V, &C) + 'static) -> Self {
        self.on_error = Some(Rc::new(f));
        self
    }

    /// Called after [`on_success`](Self::on_success) or
    /// [`on_error`](Self::on_error).
    pub fn on_settled(mut self, f: impl Fn(Result<&T, &E>, &V, &C) + 'static) -> Self {
        self.on_settled = Some(Rc::new(f));
        self
    }
}

type CallSuccess<V, T> = Box<dyn FnOnce(&T, &V)>;
type CallError<V, E> = Box<dyn FnOnce(&E, &V)>;
type CallSettled<V, T, E> = Box<dyn FnOnce(Result<&T, &E>, &V)>;

/// Callbacks for one [`Mutation::mutate_with`] call. Unlike those in
/// [`MutationOptions`], they only run if the component is still there and
/// this was its latest call.
pub struct MutateCallbacks<V, T, E> {
    on_success: Option<CallSuccess<V, T>>,
    on_error: Option<CallError<V, E>>,
    on_settled: Option<CallSettled<V, T, E>>,
}

impl<V, T, E> Default for MutateCallbacks<V, T, E> {
    fn default() -> Self {
        MutateCallbacks {
            on_success: None,
            on_error: None,
            on_settled: None,
        }
    }
}

impl<V, T, E> MutateCallbacks<V, T, E> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Called with the data and the variables when the mutation succeeds.
    pub fn on_success(mut self, f: impl FnOnce(&T, &V) + 'static) -> Self {
        self.on_success = Some(Box::new(f));
        self
    }

    /// Called with the error and the variables when it fails.
    pub fn on_error(mut self, f: impl FnOnce(&E, &V) + 'static) -> Self {
        self.on_error = Some(Box::new(f));
        self
    }

    /// Called when it finishes, after the other two.
    pub fn on_settled(mut self, f: impl FnOnce(Result<&T, &E>, &V) + 'static) -> Self {
        self.on_settled = Some(Box::new(f));
        self
    }
}

// ---------------------------------------------------------------------------
// The cache's side

/// Whether a mutation hasn't started, is running, failed or succeeded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MutationStatusKind {
    /// Not started (or [`reset`](Mutation::reset)).
    Idle,
    /// Started, and not finished: running, retrying, or paused (waiting
    /// for its scope or the network).
    Pending,
    /// Failed after its retries.
    Error,
    /// Succeeded.
    Success,
}

/// The typed half of a running mutation: sends it and runs its callbacks.
pub(crate) trait Runner {
    fn attempt(&self) -> BoxFuture<Result<Box<dyn Any + Send>, Box<dyn Any + Send>>>;
    fn on_success(&self, data: &dyn Any);
    fn on_error(&self, error: &dyn Any);
    fn on_settled(&self, result: Result<&dyn Any, &dyn Any>);
    /// The callbacks of this `mutate` call, and `mutate_async`'s future.
    fn finish(&self, result: Result<&dyn Any, &dyn Any>);
}

pub(crate) struct MutationEntry {
    id: u64,
    key: Option<QueryKey>,
    scope: Option<String>,
    status: MutationStatusKind,
    variables: Rc<dyn Any>,
    data: Option<Rc<dyn Any>>,
    error: Option<Rc<dyn Any>>,
    failure_count: u32,
    failure_reason: Option<Rc<dyn Any>>,
    submitted_at: Instant,
    settled_at: Option<Instant>,
    /// Waiting for an earlier mutation in its scope.
    paused: bool,
    /// Waiting for the network.
    offline: bool,
    observers: Vec<(u64, Rc<dyn Fn()>)>,
    unobserved_since: Option<Instant>,
    config: MutationConfig,
    task: Option<TaskHandle>,
    /// Dropped when the mutation finishes.
    runner: Option<Rc<dyn Runner>>,
}

impl MutationEntry {
    fn state(&self) -> MutationState {
        MutationState {
            id: self.id,
            key: self.key.clone(),
            scope: self.scope.clone(),
            status: self.status,
            submitted_at: self.submitted_at,
            failure_count: self.failure_count,
            is_paused: self.paused || self.offline,
            variables: self.variables.clone(),
            data: self.data.clone(),
            error: self.error.clone(),
            failure_reason: self.failure_reason.clone(),
        }
    }

    fn expired(&self, now: Instant) -> bool {
        let finished = matches!(
            self.status,
            MutationStatusKind::Success | MutationStatusKind::Error
        );
        let since = match (self.unobserved_since, self.settled_at) {
            (Some(a), Some(b)) => a.max(b),
            _ => return false,
        };
        finished
            && self.observers.is_empty()
            && since
                .checked_add(self.config.gc_time)
                .is_some_and(|end| now >= end)
    }
}

/// A mutation in the cache, as [`use_mutation_state`],
/// [`QueryClient::mutations`] and the mutation callbacks of the client
/// see it.
#[derive(Clone)]
pub struct MutationState {
    /// Unique in this client, in the order mutations started.
    pub id: u64,
    pub key: Option<QueryKey>,
    pub scope: Option<String>,
    pub status: MutationStatusKind,
    pub submitted_at: Instant,
    pub failure_count: u32,
    /// Waiting for an earlier mutation in its scope, or for the network.
    pub is_paused: bool,
    variables: Rc<dyn Any>,
    data: Option<Rc<dyn Any>>,
    error: Option<Rc<dyn Any>>,
    failure_reason: Option<Rc<dyn Any>>,
}

impl MutationState {
    /// The variables it was started with, if they are a `V`.
    pub fn variables<V: 'static>(&self) -> Option<&V> {
        self.variables.downcast_ref()
    }

    /// Its data, if it succeeded and the data is a `T`.
    pub fn data<T: 'static>(&self) -> Option<&T> {
        self.data.as_deref()?.downcast_ref()
    }

    /// Its error, if it failed and the error is an `E`.
    pub fn error<E: 'static>(&self) -> Option<&E> {
        self.error.as_deref()?.downcast_ref()
    }

    /// The error of its last failed attempt, even while retrying.
    pub fn failure_reason<E: 'static>(&self) -> Option<&E> {
        self.failure_reason.as_deref()?.downcast_ref()
    }
}

impl fmt::Debug for MutationState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MutationState")
            .field("id", &self.id)
            .field("key", &self.key)
            .field("scope", &self.scope)
            .field("status", &self.status)
            .field("failure_count", &self.failure_count)
            .field("is_paused", &self.is_paused)
            .finish_non_exhaustive()
    }
}

type MutationPredicate = Rc<dyn Fn(&MutationState) -> bool>;

/// Which mutations an operation applies to. All of them by default; each
/// method narrows it.
///
/// ```ignore
/// let saving = use_is_mutating(MutationFilters::key("notes")) > 0;
/// ```
#[derive(Clone, Default)]
pub struct MutationFilters {
    key: Option<QueryKey>,
    exact: bool,
    status: Option<MutationStatusKind>,
    predicate: Option<MutationPredicate>,
}

impl MutationFilters {
    /// Every mutation.
    pub fn all() -> MutationFilters {
        MutationFilters::default()
    }

    /// Mutations whose [`mutation_key`](MutationOptions::mutation_key)
    /// starts with `prefix`.
    pub fn key(prefix: impl Serialize) -> MutationFilters {
        MutationFilters {
            key: Some(QueryKey::new(prefix)),
            ..Default::default()
        }
    }

    /// Mutations whose key is `key`, exactly.
    pub fn exact(key: impl Serialize) -> MutationFilters {
        MutationFilters {
            key: Some(QueryKey::new(key)),
            exact: true,
            ..Default::default()
        }
    }

    /// Only mutations with this status.
    pub fn status(mut self, status: MutationStatusKind) -> Self {
        self.status = Some(status);
        self
    }

    /// Only mutations for which `f` returns true.
    pub fn predicate(mut self, f: impl Fn(&MutationState) -> bool + 'static) -> Self {
        self.predicate = Some(Rc::new(f));
        self
    }

    fn matches(&self, state: &MutationState) -> bool {
        if let Some(key) = &self.key {
            let ok = match &state.key {
                None => false,
                Some(k) if self.exact => k == key,
                Some(k) => k.starts_with(key),
            };
            if !ok {
                return false;
            }
        }
        self.status.is_none_or(|s| s == state.status)
            && self.predicate.as_ref().is_none_or(|p| p(state))
    }
}

impl<K: Serialize> From<K> for MutationFilters {
    /// Mutations whose key starts with this one.
    fn from(prefix: K) -> MutationFilters {
        MutationFilters::key(prefix)
    }
}

pub(crate) struct NewMutation {
    key: Option<QueryKey>,
    scope: Option<String>,
    defaults: MutationDefaults,
    variables: Rc<dyn Any>,
    runner: Rc<dyn Runner>,
    observer: (u64, Rc<dyn Fn()>),
}

fn erase(value: Box<dyn Any + Send>) -> Rc<dyn Any> {
    let value: Rc<dyn Any + Send> = Rc::from(value);
    value
}

impl QueryClient {
    /// Sets the options every mutation starts from.
    pub fn default_mutation_options(self, defaults: MutationDefaults) -> Self {
        self.set_default_mutation_options(defaults);
        self
    }

    /// Sets the options every mutation starts from.
    pub fn set_default_mutation_options(&self, defaults: MutationDefaults) {
        *self.0.mutation_defaults.borrow_mut() = defaults;
    }

    /// Options for mutations whose key starts with `prefix`, between the
    /// client's defaults and a mutation's own options. When several
    /// prefixes match, those set later win.
    pub fn set_mutation_defaults(&self, prefix: impl Serialize, defaults: MutationDefaults) {
        let prefix = QueryKey::new(prefix);
        let mut all = self.0.mutation_key_defaults.borrow_mut();
        all.retain(|(k, _)| *k != prefix);
        all.push((prefix, defaults));
    }

    fn mutation_config_for(
        &self,
        key: Option<&QueryKey>,
        own: &MutationDefaults,
    ) -> MutationConfig {
        let mut below = self.0.mutation_defaults.borrow().clone();
        if let Some(key) = key {
            for (prefix, defaults) in self.0.mutation_key_defaults.borrow().iter() {
                if key.starts_with(prefix) {
                    below = defaults.or(&below);
                }
            }
        }
        own.or(&below).resolve()
    }

    pub(crate) fn with_mutation<R>(
        &self,
        id: u64,
        f: impl FnOnce(&MutationEntry) -> R,
    ) -> Option<R> {
        self.0.mutations.borrow().iter().find(|m| m.id == id).map(f)
    }

    fn with_mutation_mut<R>(&self, id: u64, f: impl FnOnce(&mut MutationEntry) -> R) -> Option<R> {
        self.0
            .mutations
            .borrow_mut()
            .iter_mut()
            .find(|m| m.id == id)
            .map(f)
    }

    /// Adds a pending mutation (paused if its scope is busy). It's sent by
    /// [`start_mutation`](Self::start_mutation), after `on_mutate`.
    pub(crate) fn add_mutation(&self, new: NewMutation) -> u64 {
        self.sweep();
        let id = self.next_id();
        let config = self.mutation_config_for(new.key.as_ref(), &new.defaults);
        let now = self.now();
        {
            let mut all = self.0.mutations.borrow_mut();
            let paused = new.scope.as_ref().is_some_and(|s| {
                all.iter()
                    .any(|m| m.scope.as_ref() == Some(s) && m.status == MutationStatusKind::Pending)
            });
            all.push(MutationEntry {
                id,
                key: new.key,
                scope: new.scope,
                status: MutationStatusKind::Pending,
                variables: new.variables,
                data: None,
                error: None,
                failure_count: 0,
                failure_reason: None,
                submitted_at: now,
                settled_at: None,
                paused,
                offline: false,
                observers: vec![new.observer],
                unobserved_since: None,
                config,
                task: None,
                runner: Some(new.runner),
            });
        }
        self.emit(CacheEvent::MutationAdded(id));
        self.notify_mutation(id);
        id
    }

    /// Sends mutation `id`, unless it waits for its scope.
    pub(crate) fn start_mutation(&self, id: u64) {
        self.mutation_attempt(id);
    }

    fn mutation_attempt(&self, id: u64) {
        let online = self.is_online();
        let runner = self
            .with_mutation_mut(id, |e| {
                if e.status != MutationStatusKind::Pending || e.paused {
                    return None;
                }
                let first = e.failure_count == 0;
                e.offline = !e.config.network_mode.may_run(online, first);
                if e.offline {
                    return Some(None);
                }
                e.runner.clone().map(Some)
            })
            .flatten();
        let runner = match runner {
            None => return,
            // Paused until the device reconnects.
            Some(None) => {
                self.notify_mutation(id);
                return;
            }
            Some(Some(runner)) => runner,
        };
        let future = runner.attempt();
        let client = self.clone();
        let task = nilk::detached(|| {
            nilk::spawn_then(future, move |result| client.settle_mutation(id, result))
        });
        self.set_mutation_task(id, task);
    }

    /// Sends the mutations paused while offline, oldest first.
    pub(crate) fn resume_mutations(&self) {
        let waiting: Vec<u64> = self
            .0
            .mutations
            .borrow()
            .iter()
            .filter(|m| m.offline && m.status == MutationStatusKind::Pending)
            .map(|m| m.id)
            .collect();
        for id in waiting {
            self.mutation_attempt(id);
        }
    }

    fn set_mutation_task(&self, id: u64, task: TaskHandle) {
        if self
            .with_mutation_mut(id, |e| e.task = Some(task))
            .is_none()
        {
            task.cancel();
        }
    }

    fn settle_mutation(&self, id: u64, result: Result<Box<dyn Any + Send>, Box<dyn Any + Send>>) {
        let result = result.map(erase).map_err(erase);
        let retry_in = self
            .with_mutation_mut(id, |e| {
                e.task = None;
                match &result {
                    Ok(_) => None,
                    Err(error) => {
                        let failures = e.failure_count;
                        e.failure_count += 1;
                        e.failure_reason = Some(error.clone());
                        e.config
                            .retry
                            .should_retry(failures, &**error)
                            .then(|| e.config.retry_delay.delay(failures))
                    }
                }
            })
            .flatten();
        if let Some(delay) = retry_in {
            let client = self.clone();
            let task = nilk::detached(|| {
                nilk::spawn_then(nilk::task::sleep(delay), move |()| {
                    client.mutation_attempt(id)
                })
            });
            self.set_mutation_task(id, task);
            self.notify_mutation(id);
            return;
        }
        self.finish_mutation(id, result);
    }

    /// Runs the callbacks of a mutation that finished, in TanStack's
    /// order (the client's, then the mutation's, then the call's), then
    /// starts the next mutation in its scope.
    fn finish_mutation(&self, id: u64, result: Result<Rc<dyn Any>, Rc<dyn Any>>) {
        let Some((runner, state)) = self.with_mutation(id, |e| (e.runner.clone(), e.state()))
        else {
            return;
        };
        let r = result.as_ref().map(|d| &**d).map_err(|e| &**e);
        self.mutation_result_callbacks(&state, r);
        if let Some(run) = &runner {
            match r {
                Ok(d) => run.on_success(d),
                Err(e) => run.on_error(e),
            }
        }
        self.mutation_settled_callbacks(&state, r);
        if let Some(run) = &runner {
            run.on_settled(r);
        }
        let now = self.now();
        let scope = self
            .with_mutation_mut(id, |e| {
                match &result {
                    Ok(d) => {
                        e.status = MutationStatusKind::Success;
                        e.data = Some(d.clone());
                        e.failure_count = 0;
                        e.failure_reason = None;
                    }
                    Err(err) => {
                        e.status = MutationStatusKind::Error;
                        e.error = Some(err.clone());
                    }
                }
                e.settled_at = Some(now);
                // Drops the context and callbacks once `finish` has run.
                e.runner = None;
                e.scope.clone()
            })
            .flatten();
        self.notify_mutation(id);
        if let Some(run) = runner {
            run.finish(r);
        }
        if let Some(scope) = scope {
            self.start_next_in_scope(&scope);
        }
        self.sweep();
    }

    fn start_next_in_scope(&self, scope: &str) {
        let next = {
            let mut all = self.0.mutations.borrow_mut();
            let in_scope = |m: &MutationEntry| {
                m.scope.as_deref() == Some(scope) && m.status == MutationStatusKind::Pending
            };
            if all.iter().any(|m| in_scope(m) && !m.paused) {
                None
            } else {
                all.iter_mut().find(|m| in_scope(m)).map(|m| {
                    m.paused = false;
                    m.id
                })
            }
        };
        if let Some(id) = next {
            self.notify_mutation(id);
            self.mutation_attempt(id);
        }
    }

    pub(crate) fn notify_mutation(&self, id: u64) {
        let observers = self
            .with_mutation(id, |e| {
                e.observers
                    .iter()
                    .map(|(_, f)| f.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        for f in observers {
            f();
        }
        self.notify_listeners();
        self.emit(CacheEvent::MutationUpdated(id));
    }

    pub(crate) fn unobserve_mutation(&self, id: u64, observer: u64) {
        let now = self.now();
        self.with_mutation_mut(id, |e| {
            e.observers.retain(|(o, _)| *o != observer);
            if e.observers.is_empty() {
                e.unobserved_since = Some(now);
            }
        });
        self.sweep();
    }

    /// Drops the finished mutations no component has shown for their
    /// `gc_time`.
    pub(crate) fn sweep_mutations(&self) {
        let now = self.now();
        let removed: Vec<MutationEntry> = {
            let mut all = self.0.mutations.borrow_mut();
            if !all.iter().any(|m| m.expired(now)) {
                return;
            }
            let (gone, keep) = std::mem::take(&mut *all)
                .into_iter()
                .partition(|m| m.expired(now));
            *all = keep;
            gone
        };
        for m in &removed {
            self.emit(CacheEvent::MutationRemoved(m.id));
        }
        drop(removed);
        // The counting hooks are told after this flush: a sweep can run
        // while a component renders, when signals mustn't be set.
        let client = self.clone();
        nilk::detached(|| nilk::spawn_then(async {}, move |()| client.notify_listeners()));
    }

    /// Forgets the finished mutations.
    pub(crate) fn clear_mutations(&self) {
        let finished: Vec<u64> = self
            .0
            .mutations
            .borrow()
            .iter()
            .filter(|m| m.status != MutationStatusKind::Pending)
            .map(|m| m.id)
            .collect();
        let removed: Vec<MutationEntry> = {
            let mut all = self.0.mutations.borrow_mut();
            let (gone, keep) = std::mem::take(&mut *all)
                .into_iter()
                .partition(|m| finished.contains(&m.id));
            *all = keep;
            gone
        };
        for m in &removed {
            for (_, f) in &m.observers {
                f();
            }
            self.emit(CacheEvent::MutationRemoved(m.id));
        }
        drop(removed);
        self.notify_listeners();
    }

    /// The state of every mutation `filters` match, oldest first.
    pub fn mutations(&self, filters: impl Into<MutationFilters>) -> Vec<MutationState> {
        let filters = filters.into();
        self.sweep();
        self.0
            .mutations
            .borrow()
            .iter()
            .map(MutationEntry::state)
            .filter(|s| filters.matches(s))
            .collect()
    }

    /// How many of the mutations `filters` match are pending.
    pub fn is_mutating(&self, filters: impl Into<MutationFilters>) -> usize {
        let filters = filters.into();
        self.0
            .mutations
            .borrow()
            .iter()
            .filter(|m| m.status == MutationStatusKind::Pending)
            .filter(|m| filters.matches(&m.state()))
            .count()
    }
}

// ---------------------------------------------------------------------------
// The component's side

/// Whether the component that started a mutation is still there, and its
/// latest mutation.
struct Watch {
    mounted: Cell<bool>,
    current: Cell<Option<u64>>,
}

type Waiter<T, E> = Box<dyn FnOnce(Result<&T, &E>)>;

/// One `mutate` call.
struct Run<V, T, E, C> {
    id: Cell<u64>,
    options: MutationOptions<V, T, E, C>,
    variables: Rc<V>,
    context: RefCell<Option<Rc<C>>>,
    call: RefCell<Option<MutateCallbacks<V, T, E>>>,
    waiter: RefCell<Option<Waiter<T, E>>>,
    watch: Weak<Watch>,
}

impl<V, T, E, C> Run<V, T, E, C> {
    fn context(&self) -> Option<Rc<C>> {
        self.context.borrow().clone()
    }
}

impl<V, T, E, C> Runner for Run<V, T, E, C>
where
    V: Clone + 'static,
    T: Send + 'static,
    E: Send + 'static,
    C: 'static,
{
    fn attempt(&self) -> BoxFuture<Result<Box<dyn Any + Send>, Box<dyn Any + Send>>> {
        let future = (self.options.mutate)((*self.variables).clone());
        Box::pin(async move {
            match future.await {
                Ok(data) => Ok(Box::new(data) as Box<dyn Any + Send>),
                Err(error) => Err(Box::new(error) as Box<dyn Any + Send>),
            }
        })
    }

    fn on_success(&self, data: &dyn Any) {
        if let (Some(f), Some(data), Some(c)) = (
            &self.options.on_success,
            data.downcast_ref::<T>(),
            self.context(),
        ) {
            f(data, &self.variables, &c);
        }
    }

    fn on_error(&self, error: &dyn Any) {
        if let (Some(f), Some(error), Some(c)) = (
            &self.options.on_error,
            error.downcast_ref::<E>(),
            self.context(),
        ) {
            f(error, &self.variables, &c);
        }
    }

    fn on_settled(&self, result: Result<&dyn Any, &dyn Any>) {
        if let (Some(f), Some(result), Some(c)) = (
            &self.options.on_settled,
            typed::<T, E>(result),
            self.context(),
        ) {
            f(result, &self.variables, &c);
        }
    }

    fn finish(&self, result: Result<&dyn Any, &dyn Any>) {
        let Some(result) = typed::<T, E>(result) else {
            return;
        };
        let latest = self
            .watch
            .upgrade()
            .is_some_and(|w| w.mounted.get() && w.current.get() == Some(self.id.get()));
        let call = self.call.borrow_mut().take();
        if let (true, Some(call)) = (latest, call) {
            match result {
                Ok(data) => {
                    if let Some(f) = call.on_success {
                        f(data, &self.variables);
                    }
                }
                Err(error) => {
                    if let Some(f) = call.on_error {
                        f(error, &self.variables);
                    }
                }
            }
            if let Some(f) = call.on_settled {
                f(result, &self.variables);
            }
        }
        let waiter = self.waiter.borrow_mut().take();
        if let Some(w) = waiter {
            w(result);
        }
    }
}

fn typed<'a, T: 'static, E: 'static>(
    result: Result<&'a dyn Any, &'a dyn Any>,
) -> Option<Result<&'a T, &'a E>> {
    match result {
        Ok(d) => d.downcast_ref::<T>().map(Ok),
        Err(e) => e.downcast_ref::<E>().map(Err),
    }
}

/// The typed half of a [`Mutation`], erased so the handle needs no `C`.
trait Source<V, T, E> {
    fn mutate(
        &self,
        variables: V,
        call: Option<MutateCallbacks<V, T, E>>,
        waiter: Option<Waiter<T, E>>,
    );
    fn client(&self) -> QueryClient;
    fn current(&self) -> Option<u64>;
    fn reset(&self);
}

struct MutationCell<V, T, E, C> {
    id: u64,
    client: QueryClient,
    options: RefCell<MutationOptions<V, T, E, C>>,
    watch: Rc<Watch>,
    version: Signal<u64>,
}

impl<V, T, E, C> MutationCell<V, T, E, C> {
    fn unmount(&self) {
        self.watch.mounted.set(false);
        if let Some(id) = self.watch.current.get() {
            self.client.unobserve_mutation(id, self.id);
        }
    }
}

impl<V, T, E, C> Source<V, T, E> for MutationCell<V, T, E, C>
where
    V: Clone + 'static,
    T: Send + 'static,
    E: Send + 'static,
    C: 'static,
{
    fn mutate(
        &self,
        variables: V,
        call: Option<MutateCallbacks<V, T, E>>,
        waiter: Option<Waiter<T, E>>,
    ) {
        let options = self.options.borrow().clone();
        let variables = Rc::new(variables);
        let run = Rc::new(Run {
            id: Cell::new(0),
            options: options.clone(),
            variables: variables.clone(),
            context: RefCell::new(None),
            call: RefCell::new(call),
            waiter: RefCell::new(waiter),
            watch: Rc::downgrade(&self.watch),
        });
        let version = self.version;
        let id = self.client.add_mutation(NewMutation {
            key: options.key.clone(),
            scope: options.scope.clone(),
            defaults: options.defaults.clone(),
            variables: variables.clone() as Rc<dyn Any>,
            runner: run.clone(),
            observer: (self.id, Rc::new(move || version.update(|v| *v += 1))),
        });
        run.id.set(id);
        if let Some(old) = self.watch.current.replace(Some(id)) {
            self.client.unobserve_mutation(old, self.id);
        }
        let context = (options.on_mutate)(&variables);
        *run.context.borrow_mut() = Some(Rc::new(context));
        self.client.start_mutation(id);
        self.version.update(|v| *v += 1);
    }

    fn client(&self) -> QueryClient {
        self.client.clone()
    }

    fn current(&self) -> Option<u64> {
        self.watch.current.get()
    }

    fn reset(&self) {
        if let Some(old) = self.watch.current.take() {
            self.client.unobserve_mutation(old, self.id);
        }
        self.version.update(|v| *v += 1);
    }
}

/// A mutation's data and state, as [`Mutation::status`] puts them together.
#[derive(Clone, Debug, PartialEq)]
pub enum MutationStatus<T, E> {
    /// Not started (or reset).
    Idle,
    /// Running, retrying, or waiting for its scope.
    Pending,
    /// Failed after its retries.
    Error(E),
    /// Succeeded, with the data it returned.
    Success(T),
}

/// A mutation a component can start ([`use_mutation`]). It shows the state
/// of the latest mutation it started; reading it subscribes the component.
/// It is `Copy`: move it into handlers freely.
pub struct Mutation<V: 'static, T: 'static, E: 'static> {
    version: Signal<u64>,
    source: Signal<Rc<dyn Source<V, T, E>>>,
}

impl<V, T, E> Clone for Mutation<V, T, E> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<V, T, E> Copy for Mutation<V, T, E> {}

impl<V: 'static, T: 'static, E: 'static> Mutation<V, T, E> {
    /// Starts the mutation with `variables`: runs `on_mutate`, then sends
    /// it (at once, or when its scope is free). Calling it again while one
    /// is running starts another; the handle then shows the new one.
    pub fn mutate(&self, variables: V) {
        self.source.with_peek(|s| s.mutate(variables, None, None));
    }

    /// [`mutate`](Self::mutate), with callbacks for this call.
    pub fn mutate_with(&self, variables: V, callbacks: MutateCallbacks<V, T, E>) {
        self.source
            .with_peek(|s| s.mutate(variables, Some(callbacks), None));
    }

    /// Starts the mutation now, like [`mutate`](Self::mutate), and returns
    /// a future of its result, for code that goes on after it. The future
    /// is `Send`: await it in a task.
    ///
    /// ```ignore
    /// let done = add.mutate_async(note);
    /// spawn_then(done, move |r| if r.is_ok() { navigator.pop() });
    /// ```
    pub fn mutate_async(&self, variables: V) -> MutateFuture<T, E>
    where
        T: Clone + Send,
        E: Clone + Send,
    {
        let slot = Arc::new(Mutex::new(Slot {
            value: None,
            waker: None,
        }));
        let s = slot.clone();
        let waiter: Waiter<T, E> = Box::new(move |result| {
            let waker = {
                let mut slot = s.lock().unwrap();
                slot.value = Some(result.cloned().map_err(E::clone));
                slot.waker.take()
            };
            if let Some(w) = waker {
                w.wake();
            }
        });
        self.source
            .with_peek(|s| s.mutate(variables, None, Some(waiter)));
        MutateFuture(slot)
    }

    /// Forgets the latest mutation: the handle is idle again. The mutation
    /// itself carries on if it's running.
    pub fn reset(&self) {
        self.source.with_peek(|s| s.reset());
    }

    fn state(&self) -> Option<MutationState> {
        self.version.with(|_| ());
        let (client, id) = self.source.with_peek(|s| (s.client(), s.current()));
        client.with_mutation(id?, MutationEntry::state)
    }

    /// Whether the latest mutation is idle, pending, failed or succeeded,
    /// with its data or error.
    pub fn status(&self) -> MutationStatus<T, E>
    where
        T: Clone,
        E: Clone,
    {
        let Some(s) = self.state() else {
            return MutationStatus::Idle;
        };
        match s.status {
            MutationStatusKind::Idle => MutationStatus::Idle,
            MutationStatusKind::Pending => MutationStatus::Pending,
            MutationStatusKind::Error => match s.error::<E>() {
                Some(e) => MutationStatus::Error(e.clone()),
                None => MutationStatus::Pending,
            },
            MutationStatusKind::Success => match s.data::<T>() {
                Some(d) => MutationStatus::Success(d.clone()),
                None => MutationStatus::Pending,
            },
        }
    }

    /// The status without the data or error.
    pub fn status_kind(&self) -> MutationStatusKind {
        self.state().map_or(MutationStatusKind::Idle, |s| s.status)
    }

    /// The data the latest mutation returned, if it succeeded.
    pub fn data(&self) -> Option<T>
    where
        T: Clone,
    {
        self.state()?.data::<T>().cloned()
    }

    /// The error of the latest mutation, if it failed after its retries.
    pub fn error(&self) -> Option<E>
    where
        E: Clone,
    {
        self.state()?.error::<E>().cloned()
    }

    /// The error of the last failed attempt, even while retrying.
    pub fn failure_reason(&self) -> Option<E>
    where
        E: Clone,
    {
        self.state()?.failure_reason::<E>().cloned()
    }

    /// The variables of the latest mutation: show them while it is pending,
    /// for a simple optimistic update.
    pub fn variables(&self) -> Option<V>
    where
        V: Clone,
    {
        self.state()?.variables::<V>().cloned()
    }

    /// When the latest mutation was started.
    pub fn submitted_at(&self) -> Option<Instant> {
        self.state().map(|s| s.submitted_at)
    }

    /// How many attempts of the latest mutation have failed.
    pub fn failure_count(&self) -> u32 {
        self.state().map_or(0, |s| s.failure_count)
    }

    /// No mutation started (or reset).
    pub fn is_idle(&self) -> bool {
        self.status_kind() == MutationStatusKind::Idle
    }

    /// The latest mutation is running, retrying or waiting for its scope.
    pub fn is_pending(&self) -> bool {
        self.status_kind() == MutationStatusKind::Pending
    }

    /// The latest mutation failed.
    pub fn is_error(&self) -> bool {
        self.status_kind() == MutationStatusKind::Error
    }

    /// The latest mutation succeeded.
    pub fn is_success(&self) -> bool {
        self.status_kind() == MutationStatusKind::Success
    }

    /// The latest mutation waits for an earlier one in its scope, or for
    /// the device to come back online.
    pub fn is_paused(&self) -> bool {
        self.state().is_some_and(|s| s.is_paused)
    }
}

struct Slot<R> {
    value: Option<R>,
    waker: Option<Waker>,
}

/// The result of a [`Mutation::mutate_async`].
pub struct MutateFuture<T, E>(Arc<Mutex<Slot<Result<T, E>>>>);

impl<T, E> Future for MutateFuture<T, E> {
    type Output = Result<T, E>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut slot = self.0.lock().unwrap();
        match slot.value.take() {
            Some(v) => Poll::Ready(v),
            None => {
                slot.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }
}

/// A mutation the component can start, sent by `mutate(variables)`. See
/// [`use_mutation_with`] for callbacks and options.
///
/// ```ignore
/// let delete = use_mutation(|id: u32| async move {
///     nilk_http::delete(&format!("{API}/notes/{id}")).send().await?.error_for_status()
/// });
/// ui! { Button(label: "Delete", on_pressed: move |_| delete.mutate(id)) }
/// ```
pub fn use_mutation<V, T, E, Fut>(mutate: impl Fn(V) -> Fut + 'static) -> Mutation<V, T, E>
where
    V: Clone + 'static,
    T: Send + 'static,
    E: Send + 'static,
    Fut: Future<Output = Result<T, E>> + Send + 'static,
{
    use_mutation_with(mutation_options(mutate))
}

/// A mutation the component can start, as `options` describe
/// ([`mutation_options`]). Options are read on every render; a mutation
/// keeps those it was started with.
///
/// The mutation isn't tied to the component: if it unmounts, the mutation
/// still finishes and the callbacks of its options still run (those of a
/// [`Mutation::mutate_with`] call don't).
pub fn use_mutation_with<V, T, E, C>(options: MutationOptions<V, T, E, C>) -> Mutation<V, T, E>
where
    V: Clone + 'static,
    T: Send + 'static,
    E: Send + 'static,
    C: 'static,
{
    let client = use_query_client();
    let mut options = Some(options);
    let (cell, mutation) = use_hook(|| {
        let cell = Rc::new(MutationCell {
            id: client.next_id(),
            client,
            options: RefCell::new(options.take().expect("options")),
            watch: Rc::new(Watch {
                mounted: Cell::new(true),
                current: Cell::new(None),
            }),
            version: Signal::new(0),
        });
        let c = cell.clone();
        create_effect(move || {
            let c = c.clone();
            on_cleanup(move || c.unmount());
        });
        let source: Rc<dyn Source<V, T, E>> = cell.clone();
        let mutation = Mutation {
            version: cell.version,
            source: Signal::new(source),
        };
        (cell, mutation)
    });
    if let Some(options) = options {
        *cell.options.borrow_mut() = options;
    }
    mutation
}

/// How many of the mutations `filters` match are pending: for a "saving"
/// indicator. The component re-renders when the number changes. `filters`
/// are read on the first render only.
pub fn use_is_mutating(filters: impl Into<MutationFilters>) -> usize {
    let client = use_query_client();
    let filters = filters.into();
    let count = use_hook(|| {
        let count = Signal::new(client.is_mutating(filters.clone()));
        let id = client.next_id();
        let c = client.clone();
        client.add_listener(
            id,
            Rc::new(move || {
                let n = c.is_mutating(filters.clone());
                if count.peek() != n {
                    count.set(n);
                }
            }),
        );
        create_effect(move || {
            let client = client.clone();
            on_cleanup(move || client.remove_listener(id));
        });
        count
    });
    count.get()
}

/// `select` of each mutation `filters` match, oldest first: for showing
/// mutations started somewhere else, such as an optimistic row for each
/// note being added. The component re-renders when the list changes.
/// `filters` and `select` are read on the first render only.
///
/// ```ignore
/// let adding: Vec<NewNote> = use_mutation_state(
///     MutationFilters::key("add-note").status(MutationStatusKind::Pending),
///     |m| m.variables::<NewNote>().cloned().unwrap(),
/// );
/// ```
pub fn use_mutation_state<R>(
    filters: impl Into<MutationFilters>,
    select: impl Fn(&MutationState) -> R + 'static,
) -> Vec<R>
where
    R: PartialEq + Clone + 'static,
{
    let client = use_query_client();
    let filters = filters.into();
    let list = use_hook(|| {
        let select = Rc::new(select);
        let read = {
            let client = client.clone();
            move || -> Vec<R> {
                client
                    .mutations(filters.clone())
                    .iter()
                    .map(|m| select(m))
                    .collect()
            }
        };
        let list = Signal::new(read());
        let id = client.next_id();
        client.add_listener(
            id,
            Rc::new(move || {
                let now = read();
                if list.with_peek(|l| *l != now) {
                    list.set(now);
                }
            }),
        );
        create_effect(move || {
            let client = client.clone();
            on_cleanup(move || client.remove_listener(id));
        });
        list
    });
    list.get()
}
