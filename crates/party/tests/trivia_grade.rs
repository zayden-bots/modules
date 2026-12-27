use jiff::Timestamp;
use party::Trivia;
use party::trivia::grade::{
    LiveVerdict,
    VerdictMemory,
    auto_grade,
    is_accepted,
    live_verdict,
};
use party::trivia::judge::{JudgeReply, JudgeVerdict, parse_verdicts};
use party::trivia::{
    Answer,
    Question,
    QuestionKey,
    Response,
    Round,
    Verdict,
    reveal_label,
};
use zayden_app::applications::Slot;
use zayden_core::answer;

const JAN_01_2025: Timestamp = Timestamp::constant(1_735_689_600, 0);

const KEY: QuestionKey =
    QuestionKey::Prompt { guild_id: 1, prompt_id: 1, revision: 0 };

fn choice_question() -> Question {
    Question {
        prompt_id: Some(1),
        source_key: None,
        body: "q".to_owned(),
        format: Trivia::Choice {
            choices: vec!["a".to_owned(), "b".to_owned()],
            answer: 1,
        },
    }
}

fn open_question() -> Question {
    Question {
        prompt_id: Some(1),
        source_key: None,
        body: "q".to_owned(),
        format: Trivia::Open { accepted: vec!["The Beatles".to_owned()] },
    }
}

fn text(user_id: i64, value: &str) -> Answer {
    Answer {
        user_id,
        response: Response::Text(value.to_owned()),
        verdict: Verdict::Pending,
    }
}

#[test]
fn choice_question_grades_by_index() {
    let answers = [
        Answer {
            user_id: 1,
            response: Response::Choice(1),
            verdict: Verdict::Pending,
        },
        Answer {
            user_id: 2,
            response: Response::Choice(0),
            verdict: Verdict::Pending,
        },
        text(3, "b"),
    ];
    let graded =
        auto_grade(&choice_question(), &KEY, &answers, &VerdictMemory::new());
    assert_eq!(graded.decided, vec![(1, true), (2, false), (3, false)]);
    assert_eq!(graded.pending, Vec::new());
}

#[test]
fn open_question_matches_accepted_ignoring_case_and_punctuation() {
    let answers = [text(1, "the beatles"), text(2, "BEATLES!!")];
    let graded = auto_grade(&open_question(), &KEY, &answers, &VerdictMemory::new());
    assert_eq!(graded.decided, vec![(1, true), (2, true)]);
    assert_eq!(graded.pending, Vec::new());
}

#[test]
fn live_verdict_grades_choice_answers() {
    let memory = VerdictMemory::new();
    let right =
        live_verdict(&choice_question(), &KEY, &Response::Choice(1), &memory);
    let wrong =
        live_verdict(&choice_question(), &KEY, &Response::Choice(0), &memory);
    assert_eq!(right, LiveVerdict::Correct);
    assert_eq!(wrong, LiveVerdict::Incorrect);
}

#[test]
fn live_verdict_accepts_open_text_ignoring_case_and_article() {
    let verdict = live_verdict(
        &open_question(),
        &KEY,
        &Response::Text("the BEATLES".to_owned()),
        &VerdictMemory::new(),
    );
    assert_eq!(verdict, LiveVerdict::Correct);
}

#[test]
fn live_verdict_sends_unknown_open_text_to_review() {
    let verdict = live_verdict(
        &open_question(),
        &KEY,
        &Response::Text("Oasis".to_owned()),
        &VerdictMemory::new(),
    );
    assert_eq!(verdict, LiveVerdict::Review);
}

#[test]
fn live_verdict_follows_remembered_verdicts() {
    let memory = VerdictMemory::new();
    memory.remember(KEY, answer::key("Fab Four"), true);
    memory.remember(KEY, answer::key("Stones"), false);
    let known = live_verdict(
        &open_question(),
        &KEY,
        &Response::Text("fab four".to_owned()),
        &memory,
    );
    let rejected = live_verdict(
        &open_question(),
        &KEY,
        &Response::Text("The Stones".to_owned()),
        &memory,
    );
    assert_eq!(known, LiveVerdict::Correct);
    assert_eq!(rejected, LiveVerdict::Incorrect);
}

#[test]
fn accepted_answers_never_go_to_review() {
    let memory = VerdictMemory::new();
    memory.remember(KEY, answer::key("The Beatles"), false);
    for value in ["The Beatles", "the beatles", "Beatles?"] {
        assert!(is_accepted(&open_question(), value), "{value}");
        let response = Response::Text(value.to_owned());
        for memory in [&memory, &VerdictMemory::new()] {
            assert_eq!(
                live_verdict(&open_question(), &KEY, &response, memory),
                LiveVerdict::Correct,
                "{value}"
            );
        }
    }
}

#[test]
fn only_the_accepted_list_makes_an_answer_accepted() {
    let memory = VerdictMemory::new();
    memory.remember(KEY, answer::key("Fab Four"), true);
    let response = Response::Text("Fab Four".to_owned());
    assert_eq!(
        live_verdict(&open_question(), &KEY, &response, &memory),
        LiveVerdict::Correct
    );
    assert!(!is_accepted(&open_question(), "Fab Four"));
    assert!(!is_accepted(&choice_question(), "b"));
}

#[test]
fn memory_decides_known_answers() {
    let memory = VerdictMemory::new();
    memory.remember(KEY, answer::key("Fab Four"), true);
    memory.remember(KEY, answer::key("Rolling Stones"), false);

    let answers = [text(1, "Fab Four"), text(2, "Rolling Stones")];
    let graded = auto_grade(&open_question(), &KEY, &answers, &memory);
    assert_eq!(graded.decided, vec![(1, true), (2, false)]);
    assert_eq!(graded.pending, Vec::new());
}

#[test]
fn texts_with_equal_keys_share_a_pending_group() {
    let answers = [text(1, "Fab Four"), text(2, "fab-four!"), text(3, "Queen")];
    let graded = auto_grade(&open_question(), &KEY, &answers, &VerdictMemory::new());
    assert_eq!(graded.decided, Vec::new());
    assert_eq!(graded.pending.len(), 2);
    assert_eq!(graded.pending[0].answer_key, answer::key("Fab Four"));
    assert_eq!(graded.pending[0].sample, "Fab Four");
    assert_eq!(graded.pending[0].users, vec![1, 2]);
    assert_eq!(graded.pending[1].users, vec![3]);
}

fn round(guild_id: i64, question: Question) -> Round {
    Round {
        id: 1,
        session_id: 1,
        guild_id,
        application_id: 1,
        slot: Slot::Zayden,
        channel_id: 1,
        host_id: 1,
        reveal_secs: 30,
        source: "party".to_owned(),
        round_no: 1,
        question,
        message_id: None,
        deadline: JAN_01_2025,
        revealed_at: None,
    }
}

#[test]
fn verdict_memory_is_scoped_by_guild_and_question_text() {
    let memory = VerdictMemory::new();
    let key = round(1, open_question()).key();
    memory.remember(key.clone(), "fabfour".to_owned(), true);

    assert_eq!(memory.get(&key, "fabfour"), Some(true));
    let other_guild = round(2, open_question()).key();
    assert_ne!(key, other_guild);
    assert_eq!(memory.get(&other_guild, "fabfour"), None);

    let mut edited = open_question();
    edited.body = "changed".to_owned();
    let edited = round(1, edited).key();
    assert_ne!(key, edited);
    assert_eq!(memory.get(&edited, "fabfour"), None);
}

fn sourced_question(key: &str) -> Question {
    Question { prompt_id: None, source_key: Some(key.to_owned()), ..open_question() }
}

#[test]
fn a_sourced_question_is_keyed_by_source_and_key() {
    let from = |source: &str, key| {
        let mut round = round(1, sourced_question(key));
        source.clone_into(&mut round.source);
        round.key()
    };
    let key = from("films", "year:1");

    assert_eq!(key, from("films", "year:1"));
    assert_ne!(key, from("films", "year:2"));
    assert_ne!(key, from("games", "year:1"));
    assert_ne!(key, round(2, sourced_question("year:1")).key());
}

#[test]
fn only_a_question_without_an_origin_is_one_off() {
    let one_off = Question { prompt_id: None, ..open_question() };

    assert!(one_off.is_one_off());
    assert!(!open_question().is_one_off());
    assert!(!sourced_question("year:1").is_one_off());
    assert_eq!(round(1, one_off).key(), QuestionKey::Round(1));
}

#[test]
fn open_answers_forgive_a_typo_but_not_another_number() {
    let question = Question {
        format: Trivia::Open {
            accepted: vec!["Blade Runner 2049".to_owned(), "BR2".to_owned()],
        },
        ..open_question()
    };
    let answers =
        [text(1, "blade runer 2049"), text(2, "Blade Runner 2048"), text(3, "br2")];
    let graded = auto_grade(&question, &KEY, &answers, &VerdictMemory::new());

    assert_eq!(graded.decided, vec![(1, true), (3, true)]);
    assert_eq!(graded.pending.len(), 1);
    assert_eq!(graded.pending[0].users, vec![2]);
}

#[test]
fn graded_answers_are_ignored() {
    let mut answered = text(1, "Beatles");
    answered.verdict = Verdict::Incorrect;
    let graded =
        auto_grade(&open_question(), &KEY, &[answered], &VerdictMemory::new());
    assert_eq!(graded.decided, Vec::new());
    assert_eq!(graded.pending, Vec::new());
}

#[test]
fn parse_verdicts_handles_bad_indices() {
    let reply = JudgeReply {
        verdicts: vec![
            JudgeVerdict { index: 0, correct: true },
            JudgeVerdict { index: 0, correct: false },
            JudgeVerdict { index: 2, correct: false },
            JudgeVerdict { index: 9, correct: true },
        ],
    };
    assert_eq!(parse_verdicts(3, reply), vec![Some(true), None, Some(false)]);
}

#[test]
fn reveal_labels() {
    assert_eq!(reveal_label(30), "30s");
    assert_eq!(reveal_label(300), "5m");
    assert_eq!(reveal_label(3600), "1h");
    assert_eq!(reveal_label(21_600), "6h");
    assert_eq!(reveal_label(86_400), "1d");
    assert_eq!(reveal_label(604_800), "1w");
    assert_eq!(reveal_label(90), "90s");
}

#[test]
fn open_question_without_accepted_answers_leaves_all_pending() {
    let question = Question {
        prompt_id: None,
        source_key: None,
        body: "q".to_owned(),
        format: Trivia::Open { accepted: Vec::new() },
    };
    let answers = [text(1, "Paris"), text(2, "paris"), text(3, "Rome")];
    let graded = auto_grade(&question, &KEY, &answers, &VerdictMemory::new());
    assert_eq!(graded.decided, Vec::new());
    assert_eq!(graded.pending.len(), 2);
}
