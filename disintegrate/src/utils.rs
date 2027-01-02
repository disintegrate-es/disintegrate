#![doc(hidden)]
//! Const evaluation helpers backing the `Event` derive.
//!
//! The macros in this module are an implementation detail of `disintegrate-macros` and are
//! not covered by the semver guarantees of the crate.
//!
//! They all take the comparison or mapping function as a `const fn` *statement*, which they
//! expand inside their own block and then call by name. The statement must therefore define
//! a function literally named `compare` (for `const_slice_sort`, `const_count_dup` and
//! `const_slice_unique`) or `map` (for `const_slice_iter`).

/// Builds an array of `$len` elements of type `$ty`, using `$first` as the filler value.
///
/// A zero-length array cannot be built with the `[value; N]` syntax when no value is
/// available, hence the transmute of an empty byte array, which is sound because the
/// resulting array is empty as well.
#[macro_export]
#[doc(hidden)]
macro_rules! const_array_filled_with {
    ($ty:ty, $len:expr, $first:expr) => {
        if $len == 0 {
            #[allow(clippy::missing_transmute_annotations)]
            unsafe {
                std::mem::transmute([0u8; std::mem::size_of::<$ty>() * $len])
            }
        } else {
            [$first; $len]
        }
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! const_slice_unique {
    ($ty:ty, $a:expr, $compare:stmt) => {
        &{
            $compare
            const A: &[$ty] = $crate::const_slice_sort!($ty, $a, $compare);
            const DUPLICATES: usize = $crate::const_count_dup!(A, $compare);
            const LEN: usize = A.len() - DUPLICATES;

            let mut out: [_; LEN] = $crate::const_array_filled_with!($ty, LEN, A[0]);

            let mut r: usize = 1;
            let mut w: usize = 1;
            while r < A.len() {
                if compare(A[r], out[w - 1]) != 0 {
                    out[w] = A[r];
                    w += 1;
                }
                r += 1;
            }
            out
        }
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! const_count_dup {
    ($a:expr, $compare:stmt) => {{
        $compare
        let mut count = 0;
        let mut i = 0;
        let mut j = 1;
        while i < $a.len() {
            while j < $a.len() {
                if compare($a[i], $a[j]) == 0 {
                    count += 1;
                    break;
                }
                j += 1;
            }
            i += 1;
            j = i + 1;
        }
        count
    }};
}

#[macro_export]
#[doc(hidden)]
macro_rules! const_slices_concat {
    ($ty:ty, $a:expr, $b:expr) => {
        &{
            const A: &[$ty] = $a;
            const B: &[$ty] = $b;
            const LEN: usize = A.len() + B.len();
            let mut out: [_; LEN] = if A.len() == 0 {
                $crate::const_array_filled_with!($ty, LEN, B[0])
            } else {
                $crate::const_array_filled_with!($ty, LEN, A[0])
            };
            let mut i = 0;
            while i < A.len() {
                out[i] = A[i];
                i += 1;
            }
            i = 0;
            while i < B.len() {
                out[i + A.len()] = B[i];
                i += 1;
            }
            out
        }
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! const_slice_sort {
    ($ty:ty, $a:expr, $compare:stmt) => {
        &{
            $compare
            const A: &[$ty] = $a;
            let mut out: [_; A.len()] = $crate::const_array_filled_with!($ty, A.len(), A[0]);

            let mut i = 1;
            while i < A.len() {
                out[i] = A[i];
                let mut j = i;
                while j > 0 && compare(out[j], out[j - 1]) < 0 {
                    out.swap(j, j - 1);

                    j -= 1;
                }
                i += 1;
            }
            out
        }
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! const_slice_iter {
    ($slice:ident, $map:stmt) => {{
        $map
        let mut out: [_; $slice.len()] =
            $crate::const_array_filled_with!(&str, $slice.len(), "");
        let mut i = 0;
        while i < $slice.len() {
            out[i] = map($slice[i]);
            i += 1;
        }
        out
    }};
}

/// Returns `true` when every element of `b` is also an element of `a`.
pub const fn include(a: &[&str], b: &[&str]) -> bool {
    let mut j = 0;
    while j < b.len() {
        let mut i = 0;
        loop {
            if i == a.len() {
                return false;
            }
            if eq(a[i], b[j]) {
                break;
            }
            i += 1;
        }
        j += 1;
    }
    true
}

pub const fn compare(lhs: &str, rhs: &str) -> i8 {
    let lhs = lhs.as_bytes();
    let rhs = rhs.as_bytes();
    let lhs_len = lhs.len();
    let rhs_len = rhs.len();
    let min_len = if lhs_len < rhs_len { lhs_len } else { rhs_len };

    let mut i = 0;
    while i < min_len {
        if lhs[i] < rhs[i] {
            return -1;
        }
        if lhs[i] > rhs[i] {
            return 1;
        }
        i += 1;
    }

    if lhs_len < rhs_len {
        -1
    } else if lhs_len > rhs_len {
        1
    } else {
        0
    }
}

pub const fn eq(lhs: &str, rhs: &str) -> bool {
    let lhs = lhs.as_bytes();
    let rhs = rhs.as_bytes();
    let lhs_len = lhs.len();
    let rhs_len = rhs.len();

    if lhs_len != rhs_len {
        return false;
    }

    let mut i = 0;
    while i < lhs_len {
        if lhs[i] != rhs[i] {
            return false;
        }
        i += 1;
    }

    true
}

#[cfg(test)]
pub mod tests {
    use crate::{event::EventId, StreamItem};
    use async_trait::async_trait;
    use futures::{
        stream::{self, BoxStream},
        StreamExt,
    };
    use mockall::mock;
    use serde::{de::DeserializeOwned, Deserialize, Serialize};
    use std::{error::Error as StdError, fmt};

    use crate::{
        domain_ids,
        event::{DomainIdInfo, EventInfo},
        ident, query, BoxDynError, Decision, DomainIdSet, Event, EventSchema, EventStore,
        IdentifierType, PersistedEvent, StateMutate, StatePart, StateQuery, StateSnapshotter,
        StreamQuery,
    };

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(tag = "event_type", rename_all = "snake_case")]
    pub enum ShoppingCartEvent {
        ItemAdded { item_id: String, cart_id: String },
        ItemRemoved { item_id: String, cart_id: String },
    }

    pub fn item_added_event(item_id: &str, cart_id: &str) -> ShoppingCartEvent {
        ShoppingCartEvent::ItemAdded {
            item_id: item_id.to_string(),
            cart_id: cart_id.to_string(),
        }
    }

    pub fn item_removed_event(item_id: &str, cart_id: &str) -> ShoppingCartEvent {
        ShoppingCartEvent::ItemRemoved {
            item_id: item_id.to_string(),
            cart_id: cart_id.to_string(),
        }
    }

    pub fn event_stream<E: Event + Clone>(
        events: impl Into<Vec<E>>,
    ) -> Vec<Result<StreamItem<i64, E>, Error>> {
        events
            .into()
            .into_iter()
            .enumerate()
            .map(|(id, event)| Ok(PersistedEvent::new((id + 1) as i64, event).into()))
            .collect()
    }

    impl Event for ShoppingCartEvent {
        const SCHEMA: EventSchema = EventSchema {
            events: &["ItemAdded", "ItemRemoved"],
            events_info: &[
                &EventInfo {
                    name: "ItemAdded",
                    domain_ids: &[&ident!(#item_id), &ident!(#cart_id)],
                },
                &EventInfo {
                    name: "ItemRemoved",
                    domain_ids: &[&ident!(#item_id), &ident!(#cart_id)],
                },
            ],
            domain_ids: &[
                &DomainIdInfo {
                    ident: ident!(#cart_id),
                    type_info: IdentifierType::String,
                },
                &DomainIdInfo {
                    ident: ident!(#item_id),
                    type_info: IdentifierType::String,
                },
            ],
        };
        fn name(&self) -> &'static str {
            match self {
                ShoppingCartEvent::ItemAdded { .. } => "ItemAdded",
                ShoppingCartEvent::ItemRemoved { .. } => "ItemRemoved",
            }
        }
        fn domain_ids(&self) -> DomainIdSet {
            match self {
                ShoppingCartEvent::ItemAdded {
                    item_id, cart_id, ..
                } => domain_ids! {item_id: item_id, cart_id: cart_id},
                ShoppingCartEvent::ItemRemoved {
                    item_id, cart_id, ..
                } => domain_ids! {item_id: item_id, cart_id: cart_id},
            }
        }
    }

    #[derive(Clone)]
    pub struct MockEventStore<D> {
        pub database: D,
    }
    impl<D> MockEventStore<D> {
        pub fn new(database: D) -> Self {
            Self { database }
        }
    }

    #[derive(Debug)]
    pub struct Error;
    impl StdError for Error {}
    impl fmt::Display for Error {
        fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
            write!(f, "test error")
        }
    }

    pub trait Database {
        fn stream<QE: Event + Clone + 'static + Send + Sync>(
            &self,
            query: &StreamQuery<i64, QE>,
        ) -> Vec<Result<StreamItem<i64, QE>, Error>>;

        fn append<QE: Event + Clone + 'static + Send + Sync>(
            &self,
            events: Vec<ShoppingCartEvent>,
            query: StreamQuery<i64, QE>,
            last_event_id: i64,
        ) -> Vec<PersistedEvent<i64, ShoppingCartEvent>>;
        fn append_without_validation(
            &self,
            events: Vec<ShoppingCartEvent>,
        ) -> Vec<PersistedEvent<i64, ShoppingCartEvent>>;
    }

    mock! {
        pub Database {}
        impl Database for Database {
            fn stream<QE: Event + Clone + 'static + Send + Sync>(
                &self,
                query: &StreamQuery<i64, QE>,
            ) -> Vec<Result<StreamItem<i64, QE>, Error>>;

            fn append<QE: Event + Clone + 'static + Send + Sync>(
                &self,
                events: Vec<ShoppingCartEvent>,
                query: StreamQuery<i64, QE>,
                last_event_id: i64,
            ) -> Vec<PersistedEvent<i64, ShoppingCartEvent>>;

            fn append_without_validation(&self, events: Vec<ShoppingCartEvent>) -> Vec<PersistedEvent<i64, ShoppingCartEvent>>;
        }
        impl Clone for Database {
            fn clone(&self) -> Self;
        }
    }

    #[async_trait]
    impl<D: Database + Sync> EventStore<i64, ShoppingCartEvent> for MockEventStore<D> {
        type Error = Error;

        fn stream<'a, QE>(
            &'a self,
            query: &'a StreamQuery<i64, QE>,
        ) -> BoxStream<'a, Result<StreamItem<i64, QE>, Self::Error>>
        where
            QE: TryFrom<ShoppingCartEvent> + Event + 'static + Clone + Send + Sync,
            <QE as TryFrom<ShoppingCartEvent>>::Error: StdError + 'static + Send + Sync,
        {
            stream::iter(self.database.stream(query)).boxed()
        }

        async fn append<QE>(
            &self,
            events: Vec<ShoppingCartEvent>,
            query: StreamQuery<i64, QE>,
            last_event_id: i64,
        ) -> Result<Vec<PersistedEvent<i64, ShoppingCartEvent>>, Self::Error>
        where
            QE: Event + 'static + Clone + Send + Sync,
        {
            Ok(self.database.append(events, query, last_event_id))
        }

        async fn append_without_validation(
            &self,
            events: Vec<ShoppingCartEvent>,
        ) -> Result<Vec<PersistedEvent<i64, ShoppingCartEvent>>, Self::Error> {
            Ok(self.database.append_without_validation(events))
        }
    }
    #[derive(Default, Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
    pub struct Cart {
        pub cart_id: String,
        pub items: Vec<String>,
    }

    impl Cart {
        pub fn new(cart_id: &str) -> Self {
            Self {
                cart_id: cart_id.into(),
                ..Default::default()
            }
        }
    }

    pub fn cart<const N: usize>(cart_id: &str, items: [String; N]) -> Cart {
        Cart {
            cart_id: cart_id.to_string(),
            items: Vec::from(items),
        }
    }

    impl StateQuery for Cart {
        const NAME: &'static str = "Cart";
        type Event = ShoppingCartEvent;

        fn query<ID: EventId>(&self) -> StreamQuery<ID, Self::Event> {
            query!(ShoppingCartEvent; cart_id == self.cart_id.clone())
        }
    }

    impl StateMutate for Cart {
        fn mutate(&mut self, event: Self::Event) {
            match event {
                ShoppingCartEvent::ItemAdded { item_id, .. } => {
                    self.items.push(item_id);
                }
                ShoppingCartEvent::ItemRemoved { item_id, .. } => {
                    let index = self.items.iter().position(|i| i == &item_id).unwrap();
                    self.items.remove(index);
                }
            }
        }
    }

    #[derive(Debug, PartialEq, Eq)]
    pub struct CartError(pub String);
    impl StdError for CartError {}

    impl fmt::Display for CartError {
        fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
            write!(f, "{}", self.0)
        }
    }

    mock! {
            pub Decision{}
            impl Decision for Decision {
                type Event = ShoppingCartEvent;
                type StateQuery = Cart;
                type Error = CartError;

            fn state_query(&self) -> <Self as Decision>::StateQuery;
            fn validation_query<ID: EventId>(&self) -> Option<StreamQuery<ID, ShoppingCartEvent>>;
            fn process(&self, _state: &<Self as Decision>::StateQuery) -> Result<Vec<<Self as Decision>::Event>, <Self as Decision>::Error>;
        }
    }

    mock! {
            pub StateSnapshotter{}
            #[async_trait]
            impl StateSnapshotter<i64> for StateSnapshotter {
                async fn load_snapshot<S>(&self, default: StatePart<i64, S>) -> StatePart<i64, S>
                where
                    S: Send + Sync + DeserializeOwned + StateQuery + 'static;
                async fn store_snapshot<S>(&self, state: &StatePart<i64, S>) -> Result<(), BoxDynError>
                where
                    S: Send + Sync + Serialize + StateQuery + 'static;
            }
            impl Clone for StateSnapshotter {
                fn clone(&self) -> Self;
            }
    }
}

#[cfg(test)]
mod include_tests {
    use super::include;

    #[test]
    fn it_checks_that_every_element_is_included() {
        assert!(include(&["a", "b", "c"], &[]));
        assert!(include(&["a", "b", "c"], &["c", "a"]));
        assert!(include(&["a", "b", "c"], &["b", "b"]));
        assert!(!include(&["a", "b", "c"], &["a", "d"]));
        assert!(!include(&[], &["a"]));
    }
}
