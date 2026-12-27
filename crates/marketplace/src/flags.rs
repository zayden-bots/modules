use crate::contact;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Flag {
    FriendsAndFamily,
    Crypto,
    GiftCard,
    Scam,
    Telegram,
    WhatsApp,
    Signal,
    Email,
    Phone,
}

impl Flag {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::FriendsAndFamily => "Friends & Family",
            Self::Crypto => "Crypto",
            Self::GiftCard => "Gift cards",
            Self::Scam => "\"Scam\"",
            Self::Telegram => "Telegram",
            Self::WhatsApp => "WhatsApp",
            Self::Signal => "Signal",
            Self::Email => "Email address",
            Self::Phone => "Phone number",
        }
    }

    #[must_use]
    pub const fn removes(self) -> bool {
        matches!(self, Self::Email)
    }
}

const PHRASES: &[(Flag, &[&[&str]])] = &[
    (Flag::FriendsAndFamily, &[
        &["f", "and", "f"],
        &["f", "f"],
        &["fnf"],
        &["friends", "and", "family"],
        &["friends", "family"],
        &["friend", "and", "family"],
        &["family", "and", "friends"],
    ]),
    // No "eth": here that is a network port.
    (Flag::Crypto, &[
        &["crypto"],
        &["cryptocurrency"],
        &["bitcoin"],
        &["btc"],
        &["ethereum"],
        &["litecoin"],
        &["monero"],
        &["usdt"],
        &["usdc"],
    ]),
    (Flag::GiftCard, &[&["gift", "card"], &["gift", "cards"], &["giftcard"], &[
        "giftcards",
    ]]),
    (Flag::Scam, &[
        &["scam"],
        &["scams"],
        &["scammer"],
        &["scammers"],
        &["scammed"],
        &["scamming"],
    ]),
    (Flag::Telegram, &[&["telegram"], &["t", "me"]]),
    (Flag::WhatsApp, &[&["whatsapp"], &["whats", "app"], &["wa", "me"]]),
    // Not the word alone: here that is also what a cable carries.
    (Flag::Signal, &[
        &["on", "signal"],
        &["over", "signal"],
        &["via", "signal"],
        &["through", "signal"],
        &["use", "signal"],
        &["using", "signal"],
        &["my", "signal"],
        &["signal", "app"],
        &["signal", "me"],
    ]),
];

const NEGATIONS: [&str; 7] =
    ["no", "not", "never", "without", "dont", "wont", "cant"];
/// How many words before a phrase a negation still counts. A phrase counts as one.
const REACH: usize = 3;
/// After "crypto" these are about how a card was used.
const MINING: [&str; 4] = ["mining", "miner", "miners", "mined"];

fn sentences(text: &str) -> Vec<Vec<String>> {
    let mut sentences = vec![Vec::new()];
    let mut word = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let ends = c == '\n'
            || (matches!(c, '.' | '!' | '?' | ';')
                && chars.peek().is_none_or(|next| next.is_whitespace()));
        if c.is_alphanumeric() {
            word.extend(c.to_lowercase());
            continue;
        }
        if matches!(c, '\'' | '’') {
            continue;
        }
        if let Some(sentence) = sentences.last_mut() {
            if !word.is_empty() {
                sentence.push(std::mem::take(&mut word));
            }
            if c == '&' {
                sentence.push("and".to_owned());
            }
        }
        if ends {
            sentences.push(Vec::new());
        }
    }
    if let Some(sentence) = sentences.last_mut()
        && !word.is_empty()
    {
        sentence.push(word);
    }
    sentences
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token<'a> {
    Word(&'a str),
    Found(Flag),
}

fn tokens(mut words: &[String]) -> Vec<Token<'_>> {
    let mut tokens = Vec::new();
    while let Some((word, rest)) = words.split_first() {
        let found = PHRASES.iter().find_map(|(flag, phrases)| {
            let phrase = phrases.iter().find(|phrase| {
                words.len() >= phrase.len()
                    && words.iter().zip(**phrase).all(|(word, other)| word == other)
            })?;
            Some((*flag, words.get(phrase.len()..)?))
        });
        let (token, rest) = found
            .map_or((Token::Word(word), rest), |(flag, rest)| {
                (Token::Found(flag), rest)
            });
        tokens.push(token);
        words = rest;
    }
    tokens
}

fn mentions(tokens: &[Token<'_>]) -> impl Iterator<Item = Flag> {
    let among = |token: &Token<'_>, words: &[&str]| matches!(token, Token::Word(word) if words.contains(word));
    tokens.iter().enumerate().filter_map(move |(at, token)| {
        let Token::Found(flag) = *token else {
            return None;
        };
        let before = tokens.get(at.saturating_sub(REACH)..at).unwrap_or_default();
        let negated = before.iter().any(|token| among(token, &NEGATIONS));
        let mined = flag == Flag::Crypto
            && tokens.get(at + 1).is_some_and(|token| among(token, &MINING));
        (!negated && !mined).then_some(flag)
    })
}

#[must_use]
pub fn scan(text: &str) -> Vec<Flag> {
    let mut found = Vec::new();
    for sentence in sentences(text) {
        for flag in mentions(&tokens(&sentence)) {
            if !found.contains(&flag) {
                found.push(flag);
            }
        }
    }
    if contact::has_email(text) {
        found.push(Flag::Email);
    }
    if contact::may_have_phone(text) {
        found.push(Flag::Phone);
    }
    found
}
