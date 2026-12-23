//! The last checkup of a car, and kept answers from outside.

use aim_session::SessionStore;

const VIN: &str = "1FT7W2BT6KEC00001";

#[test]
fn the_last_checkup_replaces_the_one_before() {
    let store = SessionStore::open_in_memory().unwrap();
    assert_eq!(store.checkup(VIN).unwrap(), None);
    store.store_checkup(VIN, "2026-12-01T10:00:00Z", "{\"n\":1}").unwrap();
    store.store_checkup(&VIN.to_lowercase(), "2026-12-22T10:00:00Z", "{\"n\":2}").unwrap();
    let (at, body) = store.checkup(VIN).unwrap().unwrap();
    assert_eq!((at.as_str(), body.as_str()), ("2026-12-22T10:00:00Z", "{\"n\":2}"));
}

#[test]
fn an_answer_from_outside_is_kept_by_what_was_asked() {
    let store = SessionStore::open_in_memory().unwrap();
    store.store_online_reply("recalls/ford/f-250/2019", "https://x", "[]").unwrap();
    assert_eq!(store.online_reply("recalls/ford/f-250/2019").unwrap().unwrap().1, "[]");
    assert_eq!(store.online_reply("recalls/ford/f-150/2019").unwrap(), None);
}
