use logging::poster::messages;
use logging::queue::{Item, MOST_WAITING, Queue};
use serenity::all::{GuildId, UserId};
use zayden_app::mod_log::Source;
use zayden_core::mod_log::Entry;

const HOME: GuildId = GuildId::new(1);
const AWAY: GuildId = GuildId::new(2);
const STAFF: Option<UserId> = Some(UserId::new(7));
const BOT: Option<UserId> = Some(UserId::new(8));

const fn item(source: Source, by: Option<UserId>) -> Item {
    Item { source, by, entry: Entry::new("Title") }
}

#[test]
fn a_server_has_one_poster_until_nothing_waits() {
    let queue = Queue::default();
    let kick = || item(Source::Members, STAFF);

    assert!(queue.push(HOME, kick()));
    assert!(!queue.push(HOME, kick()));
    assert!(queue.push(AWAY, kick()));
    assert_eq!(queue.take(HOME).unwrap().items.len(), 2);

    assert!(!queue.push(HOME, kick()), "the poster is still running");
    assert_eq!(queue.take(HOME).unwrap().items.len(), 1);
    assert_eq!(queue.take(HOME), None);
    assert!(queue.push(HOME, kick()), "the poster is gone");
    assert_eq!(queue.take(AWAY).unwrap().items.len(), 1);
}

#[test]
fn what_doesnt_fit_is_counted_by_source_and_actor() {
    let queue = Queue::default();
    for _ in 0..MOST_WAITING + 3 {
        queue.push(HOME, item(Source::Members, STAFF));
    }
    queue.push(HOME, item(Source::Members, BOT));
    queue.push(HOME, item(Source::Server, STAFF));

    let mut batch = queue.take(HOME).unwrap();
    assert_eq!(batch.items.len(), MOST_WAITING);
    assert_eq!(batch.missed.len(), 3);
    assert_eq!(batch.missed.get(&(Source::Members, STAFF)), Some(&3));

    batch.retain(|source, by| source == Source::Members && by == BOT);
    assert_eq!(batch.items, []);
    assert_eq!(batch.missed.len(), 1);
    assert!(!batch.is_empty());
}

#[test]
fn a_batch_goes_back_before_what_came_since() {
    let queue = Queue::default();
    let fill = |source, count| {
        for _ in 0..count {
            queue.push(HOME, item(source, STAFF));
        }
    };

    fill(Source::Members, MOST_WAITING + 1);
    let batch = queue.take(HOME).unwrap();
    fill(Source::Server, 2);
    fill(Source::Members, 3);
    queue.put_back(HOME, batch);

    let batch = queue.take(HOME).unwrap();
    assert_eq!(batch.items.len(), MOST_WAITING);
    assert!(batch.items.iter().all(|item| item.source == Source::Members));
    assert_eq!(batch.missed.get(&(Source::Server, STAFF)), Some(&2));
    assert_eq!(batch.missed.get(&(Source::Members, STAFF)), Some(&4));
}

#[test]
fn a_message_stays_within_discords_limits() {
    let sizes = |entries: Vec<Entry>| -> Vec<usize> {
        messages(entries).iter().map(Vec::len).collect()
    };

    assert_eq!(sizes(vec![Entry::new("Title"); 23]), [10, 10, 3]);

    let long = Entry::new("Title").body(&"x".repeat(2_900));
    assert_eq!(sizes(vec![long; 5]), [2, 2, 1]);
    assert_eq!(messages(Vec::new()), Vec::<Vec<Entry>>::new());
}
