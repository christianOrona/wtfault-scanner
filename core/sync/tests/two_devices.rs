//! Two devices and one person's Drive.
//!
//! Everything here goes through the real sign-in and Drive code, over HTTP,
//! to a stand-in for Google.

use aim_session::{ChatPlace, Finding, FindingOutcome, NewTurn, SessionStore};
use aim_sync::fake::FakeGoogle;
use aim_sync::google::{finish_sign_in, start_sign_in, Drive, SignInError};
use aim_sync::{sync_once, Options, Remote, Report, SyncError};
use aim_types::{EventKind, SessionId, Vehicle};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

const VIN: &str = "1FT7W2BT6KEC00001";
const MODULES: &str = "bus.secondary.modules";

struct Device {
    store: SessionStore,
    drive: Drive,
    options: Options,
}

impl Device {
    async fn new(google: &FakeGoogle, dir: &tempfile::TempDir, id: &str) -> Device {
        let store = SessionStore::open(dir.path().join(format!("{id}.sqlite"))).unwrap();
        store.set_device(id, id).unwrap();
        Device {
            store,
            drive: signed_in(google).await,
            options: Options::all(dir.path().join(format!("{id}-work"))),
        }
    }

    async fn sync(&self) -> Report {
        let r = sync_once(&self.store, &self.drive, &self.options).await.unwrap();
        // Nothing is left lying about, whatever happened.
        let left = std::fs::read_dir(&self.options.work_dir).map(|d| d.count()).unwrap_or(0);
        assert_eq!(left, 0);
        r
    }

    fn learn(&self, claim: &str, at: &str) {
        let finding = Finding {
            subject: MODULES.into(),
            outcome: FindingOutcome::Observed,
            claim: claim.into(),
            evidence: "counted".into(),
            authority: "measured_this_session".into(),
            observed_at: at.into(),
            session_id: None,
        };
        self.store.record_finding(VIN, &finding).unwrap();
    }

    fn drive_the_car(&self, events: usize) -> SessionId {
        let session = self.store.create_session(None).unwrap();
        let v = self.store.upsert_vehicle(&Vehicle::from_vin(Some(VIN.into()))).unwrap();
        self.store.attach_vehicle(&session.id, &v.id).unwrap();
        self.more(&session.id, events);
        session.id
    }

    fn more(&self, session: &SessionId, events: usize) {
        for i in 0..events {
            let command = format!("01{i:02X}");
            self.store.append_event(session, EventKind::AdapterRequest { command }).unwrap();
        }
    }
}

async fn signed_in(google: &FakeGoogle) -> Drive {
    let (at, client) = (google.endpoints(), FakeGoogle::client());
    let started = start_sign_in(&at, &client).await.unwrap();
    assert!(google.answer(&started.user_code, true));
    let token = finish_sign_in(&at, &client, &started).await.unwrap();
    Drive::new(at, client, token).unwrap()
}

async fn pair() -> (FakeGoogle, tempfile::TempDir, Device, Device) {
    let google = FakeGoogle::start().await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (phone, desk) = tokio::join!(
        Device::new(&google, &dir, "dev_phone"),
        Device::new(&google, &dir, "dev_desk")
    );
    (google, dir, phone, desk)
}

#[tokio::test]
async fn a_chat_follows_the_person_and_a_deleted_one_leaves_both_devices() {
    let (_google, _dir, phone, desk) = pair().await;
    let say = |d: &Device, id: &str, words: &str| {
        let place = ChatPlace { vin: Some(VIN.into()), session_id: None };
        let turn = NewTurn { id: id.into(), content: words.into(), ..NewTurn::default() };
        d.store.add_chat_turn("chat_1", &place, &turn).unwrap();
    };
    say(&phone, "turn_1", "Why does it shake?");
    phone.sync().await;
    assert_eq!(desk.sync().await.chats_received, 1);
    say(&desk, "turn_2", "Only at 45, by the way.");
    desk.sync().await;
    phone.sync().await;
    let (_, turns) = phone.store.chat("chat_1").unwrap().unwrap();
    assert_eq!(turns.len(), 2);
    assert_eq!(turns[1].content, "Only at 45, by the way.");

    phone.store.delete_chat("chat_1").unwrap();
    phone.sync().await;
    desk.sync().await;
    phone.sync().await;
    assert!(phone.store.chats().unwrap().is_empty() && desk.store.chats().unwrap().is_empty());
    assert!(!desk.sync().await.received_anything());
}

#[tokio::test]
async fn both_end_up_with_everything_and_then_it_is_quiet() {
    let (google, _dir, phone, desk) = pair().await;
    phone.learn("12 modules", "2026-12-20T10:00:00Z");
    desk.learn("40 modules", "2026-12-01T10:00:00Z");
    let drive = phone.drive_the_car(30);
    desk.drive_the_car(5);

    let sent = phone.sync().await;
    assert!(sent.knowledge_sent && sent.sessions_sent == 1 && !sent.received_anything());
    let got = desk.sync().await;
    assert_eq!((got.facts_received, got.sessions_received, got.sessions_sent), (1, 1, 1));
    phone.sync().await;

    assert_eq!(phone.store.ledger(VIN).unwrap(), desk.store.ledger(VIN).unwrap());
    assert_eq!(phone.store.knowledge(VIN).unwrap().len(), 2, "neither fact was lost");
    assert_eq!(desk.store.event_count(&drive).unwrap(), phone.store.event_count(&drive).unwrap());
    assert_eq!(phone.store.shareable_sessions().unwrap().len(), 2);
    assert_eq!(desk.store.garage().unwrap().len(), 1, "one truck, met by both");

    // One more round passes on what each learned from the other, then nothing.
    desk.sync().await;
    phone.sync().await;
    desk.sync().await;
    let (files, asked) = (google.files().len(), google.drive_requests());
    assert_eq!(phone.sync().await, Report::default());
    assert_eq!(desk.sync().await, Report::default());
    assert_eq!(google.files().len(), files);
    // Listing five files two to a page, and no more, on each device.
    assert!(google.drive_requests() - asked <= 6, "{}", google.drive_requests() - asked);
}

#[tokio::test]
async fn two_devices_can_start_at_the_same_moment() {
    let (_google, _dir, phone, desk) = pair().await;
    phone.learn("12 modules", "2026-12-20T10:00:00Z");
    desk.learn("40 modules", "2026-12-01T10:00:00Z");
    phone.drive_the_car(3);
    tokio::join!(phone.sync(), desk.sync());
    tokio::join!(phone.sync(), desk.sync());
    assert_eq!(phone.store.ledger(VIN).unwrap(), desk.store.ledger(VIN).unwrap());
    assert_eq!(desk.store.shareable_sessions().unwrap().len(), 1);
}

/// The session being recorded is not finished, and one that grew since it was
/// sent is sent again in place of the shorter one.
#[tokio::test]
async fn a_session_is_sent_when_it_is_done_and_again_if_it_grew() {
    let (google, _dir, mut phone, desk) = pair().await;
    let session = phone.drive_the_car(10);
    phone.options.recording = Some(session.to_string());
    assert_eq!(phone.sync().await.sessions_sent, 0);
    phone.options.recording = None;
    assert_eq!(phone.sync().await.sessions_sent, 1);
    desk.sync().await;

    phone.more(&session, 7);
    assert_eq!(phone.sync().await.sessions_sent, 1);
    let sessions: Vec<_> =
        google.files().into_iter().filter(|f| f.name.starts_with("session-")).collect();
    assert_eq!(sessions.iter().filter(|f| !f.trashed).count(), 1);
    assert_eq!(sessions.len(), 2, "the shorter one can still be got back");
    assert_eq!(desk.sync().await.sessions_received, 1);
    assert_eq!(
        desk.store.event_count(&session).unwrap(),
        phone.store.event_count(&session).unwrap()
    );
}

#[tokio::test]
async fn on_mobile_data_what_was_learned_goes_and_recordings_wait() {
    let (_google, _dir, mut phone, desk) = pair().await;
    desk.drive_the_car(4);
    desk.sync().await;
    phone.learn("12 modules", "2026-12-20T10:00:00Z");
    phone.drive_the_car(4);
    phone.options.recordings = false;
    let r = phone.sync().await;
    assert!(r.knowledge_sent);
    assert_eq!((r.sessions_sent, r.sessions_received, r.recordings_waiting), (0, 0, 2));
    phone.options.recordings = true;
    let r = phone.sync().await;
    assert_eq!((r.sessions_sent, r.sessions_received, r.recordings_waiting), (1, 1, 0));
}

/// Told to stop, it stops between files, and the next one finishes the job.
#[tokio::test]
async fn a_sync_cut_short_is_finished_by_the_next() {
    let (_google, _dir, mut phone, desk) = pair().await;
    for _ in 0..4 {
        phone.drive_the_car(3);
    }
    let asked = Arc::new(AtomicU32::new(0));
    let count = Arc::clone(&asked);
    phone.options.stop = Arc::new(move || count.fetch_add(1, Ordering::SeqCst) >= 3);
    let r = phone.sync().await;
    assert!(r.stopped && r.sessions_sent == 2, "{r:?}");
    phone.options.stop = Arc::new(|| false);
    assert_eq!(phone.sync().await.sessions_sent, 2);
    assert_eq!(desk.sync().await.sessions_received, 4);
}

/// Damaged, foreign, or written by a newer app: named, left out, and the rest
/// still arrives. It is not fetched again until it changes.
#[tokio::test]
async fn a_file_that_is_no_good_does_not_stop_the_rest() {
    let (google, _dir, phone, desk) = pair().await;
    phone.learn("12 modules", "2026-12-20T10:00:00Z");
    phone.drive_the_car(3);
    phone.sync().await;
    let good = google.files().into_iter().find(|f| f.name.starts_with("knowledge-")).unwrap();
    google.tamper(&good.name, |f| f.content.truncate(40));

    let r = desk.sync().await;
    assert_eq!((r.facts_received, r.sessions_received), (0, 1));
    assert_eq!(r.problems.len(), 1);
    assert_eq!(r.problems[0].file, good.name);

    let asked = google.drive_requests();
    assert_eq!(desk.sync().await.problems, r.problems, "still said");
    assert!(google.drive_requests() - asked < 8, "but not fetched again");

    google.tamper(&good.name, |f| f.content = good.content.clone());
    let r = desk.sync().await;
    assert_eq!((r.facts_received, r.problems.len()), (1, 0));
}

#[tokio::test]
async fn a_file_from_a_newer_app_says_to_update() {
    let (google, dir, phone, desk) = pair().await;
    let newer = dir.path().join("newer.sqlite");
    phone.store.export_knowledge(&newer).unwrap();
    rusqlite::Connection::open(&newer)
        .unwrap()
        .execute("INSERT INTO schema_migrations VALUES (999, 'later', '')", [])
        .unwrap();
    phone.sync().await;
    let packed = {
        use std::io::Write;
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&std::fs::read(&newer).unwrap()).unwrap();
        gz.finish().unwrap()
    };
    google.tamper("knowledge-dev_phone.sqlite.gz", |f| f.content = packed);
    let r = desk.sync().await;
    assert!(r.problems[0].why.contains("Update this app"), "{:?}", r.problems);
}

/// What the person puts in the folder is theirs, and is left alone.
#[tokio::test]
async fn files_that_are_not_ours_are_left_alone() {
    let (google, _dir, phone, desk) = pair().await;
    phone.learn("12 modules", "2026-12-20T10:00:00Z");
    phone.sync().await;
    google.tamper("knowledge-dev_phone.sqlite.gz", |f| f.name = "my notes.txt".into());
    let r = desk.sync().await;
    assert_eq!((r.facts_received, r.problems.len()), (0, 0));
    // The phone finds its own gone, and puts it back.
    assert!(phone.sync().await.knowledge_sent);
    assert_eq!(desk.sync().await.facts_received, 1);
}

// ---------------------------------------------------------------- trouble

#[tokio::test]
async fn an_access_token_that_ran_out_is_renewed_quietly() {
    let (google, _dir, phone, _desk) = pair().await;
    phone.sync().await;
    google.expire_access();
    phone.learn("12 modules", "2026-12-20T10:00:00Z");
    assert!(phone.sync().await.knowledge_sent);
}

#[tokio::test]
async fn removed_access_says_to_connect_again() {
    let (google, _dir, phone, _desk) = pair().await;
    phone.sync().await;
    google.remove_access();
    let e = sync_once(&phone.store, &phone.drive, &phone.options).await.unwrap_err();
    assert_eq!(e, SyncError::SignedOut);
}

#[tokio::test]
async fn trouble_that_passes_is_waited_out_and_the_rest_is_named() {
    let (google, _dir, phone, _desk) = pair().await;
    google.trouble(&[(503, "backendError"), (403, "userRateLimitExceeded")]);
    assert!(phone.sync().await.knowledge_sent);

    google.trouble(&[(403, "storageQuotaExceeded")]);
    assert_eq!(phone.drive.list().await.unwrap_err(), SyncError::Full);
    google.trouble(&[(403, "accessNotConfigured")]);
    let e = phone.drive.list().await.unwrap_err();
    assert_eq!(e, SyncError::Refused("fake: accessNotConfigured".into()));
}

#[tokio::test]
async fn nobody_there_is_offline_and_says_no_address() {
    let google = FakeGoogle::start().await.unwrap();
    let mut at = google.endpoints();
    at.accounts = "http://127.0.0.1:1".into();
    let drive = Drive::new(at, FakeGoogle::client(), "refresh".into()).unwrap();
    let e = drive.list().await.unwrap_err();
    assert!(matches!(&e, SyncError::Offline(why) if !why.contains("127.0.0.1")), "{e:?}");
}

#[tokio::test]
async fn a_sign_in_can_end_every_way_it_can_end() {
    let google = FakeGoogle::start().await.unwrap();
    let (at, client) = (google.endpoints(), FakeGoogle::client());

    let no = start_sign_in(&at, &client).await.unwrap();
    google.answer(&no.user_code, false);
    assert_eq!(finish_sign_in(&at, &client, &no).await, Err(SignInError::Denied));

    let mut late = start_sign_in(&at, &client).await.unwrap();
    late.expires_at = std::time::Instant::now();
    assert_eq!(finish_sign_in(&at, &client, &late).await, Err(SignInError::Expired));

    google.grant_only("openid");
    let half = start_sign_in(&at, &client).await.unwrap();
    google.answer(&half.user_code, true);
    assert_eq!(finish_sign_in(&at, &client, &half).await, Err(SignInError::NotAllowed));

    let wrong = aim_sync::google::Client { id: "someone-else".into(), secret: "x".into() };
    assert!(matches!(start_sign_in(&at, &wrong).await, Err(SignInError::Client(_))));
    assert!(!format!("{client:?}").contains("fake-secret"));
}

#[tokio::test]
async fn it_can_say_whose_drive_it_is() {
    let (_google, _dir, phone, _desk) = pair().await;
    assert_eq!(phone.drive.account().await.unwrap(), "someone@example.com");
}
