//! Chats, on one device and between two.

use aim_session::{ChatPlace, NewTurn, SessionStore};

const TRUCK: &str = "1FT7W2BT6KEC00001";

struct Pair {
    phone: SessionStore,
    desk: SessionStore,
    dir: tempfile::TempDir,
    files: std::cell::Cell<u32>,
}

impl Pair {
    fn new() -> Pair {
        let dir = tempfile::tempdir().unwrap();
        let open = |id: &str| {
            let s = SessionStore::open(dir.path().join(format!("{id}.sqlite"))).unwrap();
            s.set_device(id, id).unwrap();
            s
        };
        Pair { phone: open("dev_phone"), desk: open("dev_desk"), files: Default::default(), dir }
    }

    /// What a sync does with what a device knows.
    fn send(&self, from: &SessionStore, to: &SessionStore) -> aim_session::ImportSummary {
        self.files.set(self.files.get() + 1);
        let file = self.dir.path().join(format!("part-{}.sqlite", self.files.get()));
        from.export_knowledge(&file).unwrap();
        to.import_synced(&file).unwrap()
    }

    /// Both ways until neither has news, then the two must hold the same.
    fn settle(&self) {
        for _ in 0..2 {
            self.send(&self.phone, &self.desk);
            self.send(&self.desk, &self.phone);
        }
        assert!(self.send(&self.phone, &self.desk).is_empty());
        assert_eq!(all(&self.phone), all(&self.desk));
    }
}

fn all(s: &SessionStore) -> Vec<(aim_session::ChatSummary, Vec<aim_session::ChatTurn>)> {
    s.chats().unwrap().iter().map(|c| s.chat(&c.id).unwrap().unwrap()).collect()
}

fn truck() -> ChatPlace {
    ChatPlace { vin: Some(TRUCK.into()), session_id: Some("ses_1".into()) }
}

fn say(s: &SessionStore, chat: &str, place: &ChatPlace, id: &str, words: &str) -> bool {
    let turn = NewTurn {
        id: id.into(),
        by_assistant: id.starts_with('a'),
        content: words.into(),
        ..NewTurn::default()
    };
    // Two in one millisecond would be told apart by nothing a clock says.
    std::thread::sleep(std::time::Duration::from_millis(2));
    s.add_chat_turn(chat, place, &turn).unwrap()
}

fn words(s: &SessionStore, chat: &str) -> Vec<String> {
    s.chat(chat)
        .unwrap()
        .map(|(_, t)| t.into_iter().map(|t| t.content).collect())
        .unwrap_or_default()
}

#[test]
fn a_chat_is_kept_and_listed_by_its_first_question() {
    let p = Pair::new();
    let turn = NewTurn {
        id: "q1".into(),
        content: "Why does it shake at 45?".into(),
        photos: 2,
        reply_to: Some("an earlier answer".into()),
        ..NewTurn::default()
    };
    assert!(p.phone.add_chat_turn("chat_1", &truck(), &turn).unwrap());
    assert!(p.phone.add_chat_turn("chat_1", &truck(), &turn).unwrap(), "twice is once");
    let answer = NewTurn {
        id: "a1".into(),
        by_assistant: true,
        content: "Probably the torque converter.".into(),
        model: Some("m".into()),
        tools: vec!["read_dtcs".into()],
        ..NewTurn::default()
    };
    p.phone.add_chat_turn("chat_1", &truck(), &answer).unwrap();

    let list = p.phone.chats().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!((list[0].title.as_str(), list[0].questions), ("Why does it shake at 45?", 1));
    assert_eq!(list[0].place, truck());
    let (_, turns) = p.phone.chat("chat_1").unwrap().unwrap();
    assert_eq!(turns.len(), 2);
    assert_eq!((turns[0].photos, turns[0].reply_to.as_deref()), (2, Some("an earlier answer")));
    assert_eq!(
        (turns[1].role.as_str(), &turns[1].tools[..]),
        ("assistant", &["read_dtcs".into()][..])
    );
    assert!(p.phone.chat("chat_none").unwrap().is_none());
}

#[test]
fn a_chat_about_a_photo_is_filed_under_the_car_that_comes_and_stays_there() {
    let p = Pair::new();
    say(&p.phone, "chat_1", &ChatPlace::default(), "q1", "What is this?");
    assert_eq!(p.phone.chat_place("chat_1").unwrap(), Some(ChatPlace::default()));
    say(&p.phone, "chat_1", &truck(), "q2", "And on my truck?");
    let other = ChatPlace { vin: Some("JTDKN3DU5A0000001".into()), session_id: None };
    say(&p.phone, "chat_1", &other, "q3", "Hm?");
    assert_eq!(p.phone.chat_place("chat_1").unwrap(), Some(truck()));
}

#[test]
fn asking_again_hides_what_it_replaced_and_undo_brings_it_back() {
    let p = Pair::new();
    for (id, w) in [("q1", "one"), ("a1", "first"), ("q2", "two"), ("a2", "second")] {
        say(&p.phone, "chat_1", &truck(), id, w);
    }
    let old = ["q1", "a1", "q2", "a2"].map(String::from);
    p.phone.set_turns_replaced("chat_1", &old, true).unwrap();
    say(&p.phone, "chat_1", &truck(), "q3", "one, better");
    assert_eq!(words(&p.phone, "chat_1"), ["one, better"]);
    assert_eq!(p.phone.chats().unwrap()[0].title, "one, better");
    p.settle();

    p.desk.set_turns_replaced("chat_1", &old, false).unwrap();
    p.desk.set_turns_replaced("chat_1", &["q3".into()], true).unwrap();
    p.settle();
    assert_eq!(words(&p.phone, "chat_1"), ["one", "first", "two", "second"]);
    // Another chat's turns are not this one's to replace.
    p.phone.set_turns_replaced("chat_2", &old, true).unwrap();
    assert_eq!(words(&p.phone, "chat_1").len(), 4);
}

#[test]
fn a_chat_goes_on_from_one_device_to_the_other() {
    let p = Pair::new();
    say(&p.phone, "chat_1", &truck(), "q1", "one");
    say(&p.phone, "chat_1", &truck(), "a1", "first");
    assert_eq!(p.send(&p.phone, &p.desk).chats_added, 1);
    say(&p.desk, "chat_1", &truck(), "q2", "two");
    say(&p.phone, "chat_2", &truck(), "q9", "something else");
    p.settle();
    assert_eq!(words(&p.phone, "chat_1"), ["one", "first", "two"]);
    assert_eq!(p.desk.chats().unwrap().len(), 2);
}

#[test]
fn a_photo_chat_filed_under_two_cars_at_once_ends_under_the_same_one() {
    let p = Pair::new();
    say(&p.phone, "chat_1", &ChatPlace::default(), "q1", "What is this?");
    p.settle();
    let car = |vin: &str| ChatPlace { vin: Some(vin.into()), session_id: None };
    say(&p.phone, "chat_1", &car(TRUCK), "q2", "here?");
    say(&p.desk, "chat_1", &car("JTDKN3DU5A0000001"), "q3", "or here?");
    p.settle();
}

#[test]
fn a_deleted_chat_goes_everywhere_and_does_not_come_back() {
    let p = Pair::new();
    say(&p.phone, "chat_1", &truck(), "q1", "a secret kept in nobodys memory");
    p.settle();
    // The other device goes on with it, not knowing.
    assert!(p.desk.delete_chat("chat_1").unwrap());
    say(&p.phone, "chat_1", &truck(), "q2", "still here?");
    p.settle();
    assert!(p.phone.chats().unwrap().is_empty() && p.desk.chats().unwrap().is_empty());
    assert!(!say(&p.phone, "chat_1", &truck(), "q3", "hello?"), "it says so");
    assert!(p.phone.chats().unwrap().is_empty());
    assert!(!p.desk.delete_chat("chat_1").unwrap(), "there is none any more");

    // Gone from the file, not only from the list.
    let Pair { phone, desk, dir, .. } = p;
    drop((phone, desk));
    let secret = b"a secret kept in nobodys memory";
    let holds =
        |f: &std::path::Path| std::fs::read(f).unwrap().windows(secret.len()).any(|w| w == secret);
    let left: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|f| f.unwrap().path())
        .filter(|f| !f.to_string_lossy().contains("part-") && holds(f))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}
