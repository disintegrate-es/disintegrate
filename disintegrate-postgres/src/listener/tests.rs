use super::*;

use async_trait::async_trait;
use disintegrate::{
    domain_ids, ident, query, DomainIdInfo, DomainIdSet, EventInfo, EventSchema, EventStore,
    IdentifierType, PersistedEvent, StreamQuery,
};
use disintegrate_serde::serde::json::Json;

use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event_type", rename_all = "snake_case")]
enum ShoppingCartEvent {
    Added(CartEventPayload),
    Removed(CartEventPayload),
}

impl Event for ShoppingCartEvent {
    const SCHEMA: EventSchema = EventSchema {
        events: &["ShoppingCartAdded", "ShoppingCartRemoved"],
        events_info: &[
            &EventInfo {
                name: "ShoppingCartAdded",
                domain_ids: &[&ident!(#product_id), &ident!(#cart_id)],
            },
            &EventInfo {
                name: "ShoppingCartRemoved",
                domain_ids: &[&ident!(#product_id), &ident!(#cart_id)],
            },
        ],
        domain_ids: &[
            &DomainIdInfo {
                ident: ident!(#cart_id),
                type_info: IdentifierType::String,
            },
            &DomainIdInfo {
                ident: ident!(#product_id),
                type_info: IdentifierType::String,
            },
        ],
    };

    fn name(&self) -> &'static str {
        match self {
            ShoppingCartEvent::Added { .. } => "ShoppingCartAdded",
            ShoppingCartEvent::Removed { .. } => "ShoppingCartRemoved",
        }
    }
    fn domain_ids(&self) -> DomainIdSet {
        match self {
            ShoppingCartEvent::Added(payload) | ShoppingCartEvent::Removed(payload) => {
                domain_ids! {product_id: payload.product_id, cart_id: payload.cart_id}
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct CartEventPayload {
    cart_id: String,
    product_id: String,
    quantity: i64,
}

#[derive(FromRow, Debug)]
struct Cart {
    cart_id: String,
    product_id: String,
    quantity: i32,
}

impl Cart {
    async fn carts(pool: &PgPool) -> Result<Vec<Cart>, sqlx::Error> {
        sqlx::query_as::<_, Cart>("SELECT cart_id, product_id, quantity FROM carts")
            .fetch_all(pool)
            .await
    }
}

/// How long a listener test waits for the expected rows before giving up. Generous, because
/// it is only ever reached when the test is about to fail: the happy path returns as soon as
/// the rows show up.
const LISTENER_TIMEOUT: Duration = Duration::from_secs(30);

/// Resolves once the `carts` table holds `expected` rows.
///
/// Used as the shutdown signal of a listener, so that the test waits for the work to be done
/// instead of for a fixed amount of time, which makes it fail on a loaded machine.
async fn wait_for_carts(pool: PgPool, expected: usize) {
    let deadline = tokio::time::Instant::now() + LISTENER_TIMEOUT;
    while tokio::time::Instant::now() < deadline {
        if Cart::carts(&pool).await.is_ok_and(|c| c.len() >= expected) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

struct CartEventHandler {
    query: StreamQuery<PgEventId, ShoppingCartEvent>,
    pool: PgPool,
}

impl CartEventHandler {
    async fn new(pool: PgPool) -> Result<Self, sqlx::Error> {
        sqlx::query(
            r#"
        CREATE TABLE IF NOT EXISTS carts (
           product_id TEXT,
           cart_id TEXT,
           quantity INT 
        )"#,
        )
        .execute(&pool)
        .await?;
        Ok(Self {
            query: query!(ShoppingCartEvent),
            pool,
        })
    }
}

#[async_trait]
impl EventListener<PgEventId, ShoppingCartEvent> for CartEventHandler {
    type Error = sqlx::Error;
    fn id(&self) -> &'static str {
        "carts"
    }

    fn query(&self) -> &StreamQuery<PgEventId, ShoppingCartEvent> {
        &self.query
    }

    async fn handle(
        &self,
        persisted_event: PersistedEvent<PgEventId, ShoppingCartEvent>,
    ) -> Result<(), Self::Error> {
        match persisted_event.into_inner() {
            ShoppingCartEvent::Added(payload) => {
                sqlx::query("INSERT INTO carts (cart_id, product_id, quantity) VALUES($1, $2, $3)")
                    .bind(payload.cart_id.clone())
                    .bind(payload.product_id.clone())
                    .bind(payload.quantity)
                    .execute(&self.pool)
                    .await
                    .unwrap();
            }
            ShoppingCartEvent::Removed(_) => unimplemented!(),
        }
        Ok(())
    }
}

#[sqlx::test]
async fn it_handles_events(pool: PgPool) {
    let event_store = PgEventStore::<ShoppingCartEvent, Json<ShoppingCartEvent>>::try_new(
        pool.clone(),
        Json::default(),
    )
    .await
    .unwrap();

    let event_handler_executor = PgEventListenerExecutor::new(
        event_store.clone(),
        CartEventHandler::new(pool.clone()).await.unwrap(),
        CancellationToken::new(),
        PgEventListenerConfig::poller(Duration::from_secs(1)),
    );

    let cart_id = "cart_1".to_string();
    let product_id = "product_1".to_string();
    let query = query!(ShoppingCartEvent; cart_id == cart_id, product_id == product_id);
    let _result = event_store
        .append(
            vec![ShoppingCartEvent::Added(CartEventPayload {
                cart_id,
                product_id,
                quantity: 1,
            })],
            query,
            0,
        )
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    event_handler_executor
        .handle_events_from(0, &mut tx)
        .await
        .unwrap();

    let carts = Cart::carts(&pool).await.unwrap();
    assert_eq!(carts.len(), 1);
    let first_row = carts.first().unwrap();
    assert_eq!("cart_1", &first_row.cart_id);
    assert_eq!("product_1", &first_row.product_id);
    assert_eq!(1, first_row.quantity);
}

#[sqlx::test]
async fn it_runs_event_listeners(pool: PgPool) {
    let event_store = PgEventStore::<ShoppingCartEvent, Json<ShoppingCartEvent>>::try_new(
        pool.clone(),
        Json::default(),
    )
    .await
    .unwrap();

    let cart_id = "cart_1".to_string();
    let product_id = "product_1".to_string();
    let query = query!(ShoppingCartEvent; cart_id == cart_id, product_id == product_id);
    let append_result = event_store
        .append(
            vec![ShoppingCartEvent::Added(CartEventPayload {
                cart_id,
                product_id,
                quantity: 1,
            })],
            query,
            0,
        )
        .await;

    PgEventListener::builder(event_store.clone())
        .register_listener(
            CartEventHandler::new(pool.clone()).await.unwrap(),
            PgEventListenerConfig::poller(Duration::from_millis(10)),
        )
        .start_with_shutdown(wait_for_carts(pool.clone(), 1))
        .await
        .unwrap();

    assert!(append_result.is_ok());
    let carts = Cart::carts(&pool).await.unwrap();
    assert_eq!(carts.len(), 1);
    let first_row = carts.first().unwrap();
    assert_eq!("cart_1", &first_row.cart_id);
    assert_eq!("product_1", &first_row.product_id);
    assert_eq!(1, first_row.quantity);
}

#[sqlx::test]
async fn it_runs_event_listener_with_db_listener(pool: PgPool) {
    let event_store = PgEventStore::<ShoppingCartEvent, Json<ShoppingCartEvent>>::try_new(
        pool.clone(),
        Json::default(),
    )
    .await
    .unwrap();

    let cart_id = "cart_1".to_string();
    let product_id = "product_1".to_string();
    let query = query!(ShoppingCartEvent; cart_id == cart_id, product_id == product_id);
    let append_result = event_store
        .append(
            vec![ShoppingCartEvent::Added(CartEventPayload {
                cart_id,
                product_id,
                quantity: 1,
            })],
            query,
            0,
        )
        .await;

    PgEventListener::builder(event_store.clone())
        .register_listener(
            CartEventHandler::new(pool.clone()).await.unwrap(),
            PgEventListenerConfig::poller(Duration::from_millis(5000)).with_notifier(),
        )
        .start_with_shutdown(wait_for_carts(pool.clone(), 1))
        .await
        .unwrap();

    assert!(append_result.is_ok());
    let carts = Cart::carts(&pool).await.unwrap();
    assert_eq!(carts.len(), 1);
    let first_row = carts.first().unwrap();
    assert_eq!("cart_1", &first_row.cart_id);
    assert_eq!("product_1", &first_row.product_id);
    assert_eq!(1, first_row.quantity);
}
