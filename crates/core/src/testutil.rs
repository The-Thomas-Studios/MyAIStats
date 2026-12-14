//! Helpers shared by unit tests.

use crate::db::{Db, RowCtx};
use crate::model::UsageEvent;
use crate::pricing::PriceBook;
use crate::tz::Bucketer;

/// An in-memory database holding `events` with sessions and rollups built.
pub fn db_with(events: &[UsageEvent], tz: &str) -> Db {
    let mut db = Db::open_in_memory().unwrap();
    insert(&mut db, events, tz);
    db
}

pub fn insert(db: &mut Db, events: &[UsageEvent], tz: &str) {
    let b = Bucketer::from_name(tz);
    let prices = PriceBook::new(Vec::new(), Vec::new());
    let tx = db.transaction().unwrap();
    let ctx = RowCtx {
        bucketer: &b,
        prices: &prices,
        machine: "",
        file_id: None,
    };
    Db::upsert_events(&tx, events, &ctx).unwrap();
    Db::rebuild_all_sessions(&tx).unwrap();
    Db::rebuild_all_rollups(&tx).unwrap();
    tx.commit().unwrap();
}
