//! Cache events: callbacks for every query and mutation (a global error
//! toast, say), and a stream of changes to the cache.

use std::any::Any;
use std::rc::Rc;

use crate::client::QueryClient;
use crate::key::QueryKey;
use crate::mutation::MutationState;

/// A change to the cache, as [`QueryClient::subscribe`] reports it.
#[derive(Clone, Debug, PartialEq)]
pub enum CacheEvent {
    /// A query was added to the cache.
    QueryAdded(QueryKey),
    /// A query's data, error or fetch status changed, or it was invalidated.
    QueryUpdated(QueryKey),
    /// A query was dropped from the cache.
    QueryRemoved(QueryKey),
    /// A mutation started ([`MutationState::id`]).
    MutationAdded(u64),
    /// A mutation's state changed.
    MutationUpdated(u64),
    /// A finished mutation was dropped from the cache.
    MutationRemoved(u64),
}

/// What [`QueryClient::subscribe`] returns, to unsubscribe with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SubscriptionId(u64);

type QueryCallback = Rc<dyn Fn(&QueryKey, &dyn Any)>;
type QuerySettled = Rc<dyn Fn(&QueryKey, Result<&dyn Any, &dyn Any>)>;
type MutationCallback = Rc<dyn Fn(&MutationState, &dyn Any)>;
type MutationSettled = Rc<dyn Fn(&MutationState, Result<&dyn Any, &dyn Any>)>;
type Subscriber = Rc<dyn Fn(&CacheEvent)>;

#[derive(Default)]
pub(crate) struct Callbacks {
    query_success: Vec<QueryCallback>,
    query_error: Vec<QueryCallback>,
    query_settled: Vec<QuerySettled>,
    mutation_success: Vec<MutationCallback>,
    mutation_error: Vec<MutationCallback>,
    mutation_settled: Vec<MutationSettled>,
    subscribers: Vec<(u64, Subscriber)>,
}

impl QueryClient {
    /// Calls `f(key, data)` whenever a query's fetch succeeds. The data is
    /// a `&dyn Any`: `data.downcast_ref::<Vec<Note>>()` gets it back.
    pub fn on_query_success(self, f: impl Fn(&QueryKey, &dyn Any) + 'static) -> Self {
        self.0.callbacks.borrow_mut().query_success.push(Rc::new(f));
        self
    }

    /// Calls `f(key, error)` whenever a query's fetch fails after its
    /// retries: for a global error toast.
    ///
    /// ```ignore
    /// QueryClient::new().on_query_error(move |_, e| {
    ///     if let Some(e) = e.downcast_ref::<nilk_http::Error>() {
    ///         toast.show(format!("Couldn't load: {e}"));
    ///     }
    /// })
    /// ```
    pub fn on_query_error(self, f: impl Fn(&QueryKey, &dyn Any) + 'static) -> Self {
        self.0.callbacks.borrow_mut().query_error.push(Rc::new(f));
        self
    }

    /// Calls `f(key, result)` whenever a query's fetch finishes, after
    /// [`on_query_success`](Self::on_query_success) or
    /// [`on_query_error`](Self::on_query_error).
    pub fn on_query_settled(
        self,
        f: impl Fn(&QueryKey, Result<&dyn Any, &dyn Any>) + 'static,
    ) -> Self {
        self.0.callbacks.borrow_mut().query_settled.push(Rc::new(f));
        self
    }

    /// Calls `f(mutation, data)` whenever a mutation succeeds, before the
    /// mutation's own `on_success`.
    pub fn on_mutation_success(self, f: impl Fn(&MutationState, &dyn Any) + 'static) -> Self {
        self.0
            .callbacks
            .borrow_mut()
            .mutation_success
            .push(Rc::new(f));
        self
    }

    /// Calls `f(mutation, error)` whenever a mutation fails after its
    /// retries, before the mutation's own `on_error`.
    pub fn on_mutation_error(self, f: impl Fn(&MutationState, &dyn Any) + 'static) -> Self {
        self.0
            .callbacks
            .borrow_mut()
            .mutation_error
            .push(Rc::new(f));
        self
    }

    /// Calls `f(mutation, result)` whenever a mutation finishes, before the
    /// mutation's own `on_settled`.
    pub fn on_mutation_settled(
        self,
        f: impl Fn(&MutationState, Result<&dyn Any, &dyn Any>) + 'static,
    ) -> Self {
        self.0
            .callbacks
            .borrow_mut()
            .mutation_settled
            .push(Rc::new(f));
        self
    }

    /// Calls `f` with every change to the cache, until
    /// [`unsubscribe`](Self::unsubscribe). For logging, or a devtools view.
    pub fn subscribe(&self, f: impl Fn(&CacheEvent) + 'static) -> SubscriptionId {
        let id = self.next_id();
        self.0
            .callbacks
            .borrow_mut()
            .subscribers
            .push((id, Rc::new(f)));
        SubscriptionId(id)
    }

    /// Stops a [`subscribe`](Self::subscribe).
    pub fn unsubscribe(&self, id: SubscriptionId) {
        self.0
            .callbacks
            .borrow_mut()
            .subscribers
            .retain(|(i, _)| *i != id.0);
    }

    pub(crate) fn emit(&self, event: CacheEvent) {
        let subscribers: Vec<Subscriber> = {
            let callbacks = self.0.callbacks.borrow();
            if callbacks.subscribers.is_empty() {
                return;
            }
            callbacks
                .subscribers
                .iter()
                .map(|(_, f)| f.clone())
                .collect()
        };
        for f in subscribers {
            f(&event);
        }
    }

    /// The global callbacks for a query's fetch that finished.
    pub(crate) fn query_callbacks(&self, key: &QueryKey, result: Result<&dyn Any, &dyn Any>) {
        let (each, settled) = {
            let c = self.0.callbacks.borrow();
            let each = match result {
                Ok(_) => c.query_success.clone(),
                Err(_) => c.query_error.clone(),
            };
            (each, c.query_settled.clone())
        };
        let value = match result {
            Ok(d) => d,
            Err(e) => e,
        };
        for f in each {
            f(key, value);
        }
        for f in settled {
            f(key, result);
        }
    }

    /// The global success or error callbacks of a mutation that finished.
    pub(crate) fn mutation_result_callbacks(
        &self,
        state: &MutationState,
        result: Result<&dyn Any, &dyn Any>,
    ) {
        let each = {
            let c = self.0.callbacks.borrow();
            match result {
                Ok(_) => c.mutation_success.clone(),
                Err(_) => c.mutation_error.clone(),
            }
        };
        let value = match result {
            Ok(d) => d,
            Err(e) => e,
        };
        for f in each {
            f(state, value);
        }
    }

    /// The global settled callbacks of a mutation that finished.
    pub(crate) fn mutation_settled_callbacks(
        &self,
        state: &MutationState,
        result: Result<&dyn Any, &dyn Any>,
    ) {
        let settled = self.0.callbacks.borrow().mutation_settled.clone();
        for f in settled {
            f(state, result);
        }
    }
}
