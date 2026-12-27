use std::collections::BTreeSet;

/// What people write for a currency, in lower case.
const CURRENCIES: [(&str, &[&str]); 17] = [
    ("EUR", &["€", "eur", "euro", "euros"]),
    ("USD", &["$", "us$", "usd", "dollar", "dollars"]),
    ("GBP", &["£", "gbp", "pound", "pounds", "quid"]),
    ("CHF", &["chf"]),
    ("SEK", &["sek"]),
    ("NOK", &["nok"]),
    ("DKK", &["dkk"]),
    // Swedish, Norwegian or Danish; the same word means the same one.
    ("KR", &["kr"]),
    ("PLN", &["pln", "zł"]),
    ("CZK", &["czk", "kč"]),
    ("HUF", &["huf"]),
    ("RON", &["ron", "lei"]),
    ("CAD", &["ca$", "c$", "cad"]),
    ("AUD", &["au$", "a$", "aud"]),
    ("NZD", &["nz$", "nzd"]),
    ("JPY", &["¥", "jpy", "yen"]),
    ("INR", &["₹", "inr"]),
];

fn currency(word: &str) -> Option<&'static str> {
    CURRENCIES
        .iter()
        .find(|(_, words)| words.contains(&word))
        .map(|(currency, _)| *currency)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Price {
    cents: u64,
    /// `None` without one, and with several.
    currency: Option<&'static str>,
    /// Everything but the number.
    words: Vec<String>,
}

fn digits(text: &str) -> &str {
    let end = text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len());
    text.get(..end).unwrap_or_default()
}

fn groups(text: &str) -> (Vec<(Option<char>, &str)>, usize) {
    let first = digits(text);
    let mut groups = vec![(None, first)];
    let mut end = first.len();
    while let Some(mark) = text.get(end..).and_then(|rest| rest.chars().next()) {
        let start = end + mark.len_utf8();
        let next = digits(text.get(start..).unwrap_or_default());
        let joins = match mark {
            '.' | ',' | '\'' | '’' => !next.is_empty(),
            // Two numbers can stand side by side, so only as in "1 200".
            ' ' | '\u{a0}' | '\u{202f}' => {
                next.len() == 3
                    && first.len() <= 3
                    && groups.iter().skip(1).all(|(_, group)| group.len() == 3)
            },
            _ => false,
        };
        if !joins {
            break;
        }
        groups.push((Some(mark), next));
        end = start + next.len();
    }
    (groups, end)
}

fn cents(groups: &[(Option<char>, &str)]) -> Option<u64> {
    let (&(mark, last), before) = groups.split_last()?;
    let is_decimal = matches!(mark, Some('.' | ','))
        && last.len() <= 2
        && before.iter().all(|(other, _)| *other != mark);
    let (whole, fraction) = if is_decimal { (before, last) } else { (groups, "") };

    let (&(_, first), thousands) = whole.split_first()?;
    let mark = thousands.first().and_then(|(mark, _)| *mark);
    if !thousands.is_empty()
        && (first.len() > 3
            || first.starts_with('0')
            || thousands.iter().any(|(m, group)| *m != mark || group.len() != 3))
    {
        return None;
    }
    let whole: String = whole.iter().map(|(_, group)| *group).collect();
    format!("{whole}{fraction:0<2}").parse().ok()
}

fn parse(text: &str) -> Option<Price> {
    let mut amounts = Vec::new();
    let mut words = Vec::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let run = |of: fn(char) -> bool| {
            rest.find(|c| !of(c)).map_or(rest, |end| rest.get(..end).unwrap_or(rest))
        };
        let taken = if c.is_ascii_digit() {
            let (groups, length) = groups(rest);
            let after = rest.get(length..).unwrap_or_default();
            let glued: String =
                after.chars().take_while(|c| c.is_alphanumeric()).collect();
            let is_amount = !after.starts_with('%')
                && (glued.is_empty() || currency(&glued.to_lowercase()).is_some());
            if is_amount {
                amounts.push(cents(&groups)?);
                length
            } else {
                // Part of a name, as in "16GB" or "2x".
                let name = rest.get(..length + glued.len()).unwrap_or(rest);
                words.push(name.to_lowercase());
                name.len()
            }
        } else if c.is_alphabetic() {
            let letters = run(char::is_alphabetic);
            let after = rest.get(letters.len()..).unwrap_or_default();
            // "EUR120" is a price, and "RTX3090" isn't. "HK$" isn't the plain
            // dollar.
            let word = if after.starts_with('$') {
                rest.get(..=letters.len()).unwrap_or(letters)
            } else if currency(&letters.to_lowercase()).is_some() {
                letters
            } else {
                run(char::is_alphanumeric)
            };
            words.push(word.to_lowercase());
            word.len()
        } else {
            let sign = c.to_string();
            if currency(&sign).is_some() {
                words.push(sign);
            }
            c.len_utf8()
        };
        rest = rest.get(taken..).unwrap_or_default();
    }

    let [cents] = amounts[..] else {
        return None;
    };
    let named: BTreeSet<_> =
        words.iter().filter_map(|word| currency(word)).collect();
    let currency = named.first().copied().filter(|_| named.len() == 1);
    Some(Price { cents, currency, words })
}

#[must_use]
pub fn is_lower(new: &str, old: &str) -> bool {
    let (Some(new), Some(old)) = (parse(new), parse(old)) else {
        return false;
    };
    let same_currency = new.currency.is_some() && new.currency == old.currency;
    (same_currency || new.words == old.words) && new.cents < old.cents
}
