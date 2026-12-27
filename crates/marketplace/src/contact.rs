use std::ops::Range;

const LOCAL_HOSTS: [&str; 5] = ["lan", "local", "localdomain", "home", "internal"];

fn emails(text: &str) -> Vec<Range<usize>> {
    let local =
        |c: &char| c.is_alphanumeric() || matches!(c, '.' | '_' | '%' | '+' | '-');
    let host = |c: &char| c.is_alphanumeric() || matches!(c, '.' | '-');
    let length = |c: char| c.len_utf8();

    let mut found = Vec::new();
    for (at, _) in text.match_indices('@') {
        let (before, after) = text.split_at(at);
        let after = after.strip_prefix('@').unwrap_or(after);
        let name: usize = before.chars().rev().take_while(local).map(length).sum();
        // As in "3200@CL16.Both sticks work".
        let is_speed = name <= 5
            && before
                .chars()
                .rev()
                .take(name)
                .all(|c| c.is_ascii_digit() || c == '.');
        let domain: usize = after.chars().take_while(host).map(length).sum();
        let domain =
            after.get(..domain).unwrap_or_default().trim_end_matches(['.', '-']);
        let is_domain = domain.rsplit_once('.').is_some_and(|(name, last)| {
            !name.is_empty()
                && last.chars().count() >= 2
                && last.chars().all(char::is_alphabetic)
                && !LOCAL_HOSTS.contains(&last.to_lowercase().as_str())
        });
        if name > 0 && !is_speed && is_domain {
            found.push(at - name..at + 1 + domain.len());
        }
    }
    found
}

#[derive(Debug, Clone)]
struct Group<'a> {
    at: Range<usize>,
    gap: &'a str,
}

fn groups(text: &str) -> Vec<Group<'_>> {
    let mut groups: Vec<Group<'_>> = Vec::new();
    let mut end = 0;
    let mut rest = text;
    while let Some(skipped) = rest.find(|c: char| c.is_ascii_digit()) {
        let start = end + skipped;
        let gap = text.get(end..start).unwrap_or_default();
        let digits = text.get(start..).unwrap_or_default();
        let length =
            digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len());
        groups.push(Group { at: start..start + length, gap });
        end = start + length;
        rest = text.get(end..).unwrap_or_default();
    }
    groups
}

fn joins(gap: &str) -> bool {
    let odd = |c: char| {
        let mark =
            matches!(c, '-' | '.' | '/' | '(' | ')' | '\u{2010}'..='\u{2013}');
        !mark && (!c.is_whitespace() || matches!(c, '\n' | '\r'))
    };
    (1..=3).contains(&gap.chars().count()) && !gap.contains(odd)
}

fn adds_up(text: &str, groups: &[Group<'_>], total: &Range<usize>) -> Option<usize> {
    let mut digits = 0;
    let mut end = None;
    for (index, group) in groups.iter().enumerate() {
        digits += group.at.len();
        if digits >= total.end || (index > 0 && !joins(group.gap)) {
            break;
        }
        // A price can follow a number.
        if digits >= total.start && !is_amount(text.get(group.at.end..)?) {
            end = Some(group.at.end);
        }
    }
    end
}

fn shaped(groups: &[Group<'_>], lengths: &[usize]) -> Option<usize> {
    let groups = groups.get(..lengths.len())?;
    let fits = groups.iter().map(|group| group.at.len()).eq(lengths.iter().copied())
        && groups.iter().skip(1).all(|group| joins(group.gap));
    groups.last().filter(|_| fits).map(|group| group.at.end)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    Clear,
    Vague,
}

const PART_LABELS: [&str; 10] = [
    "s/n",
    "p/n",
    " sn",
    " pn",
    "serial",
    "serial number",
    "part number",
    "part no",
    "model",
    "model number",
];
const UNITS: [&str; 20] = [
    "gb", "gib", "tb", "tib", "mb", "mib", "mhz", "ghz", "hz", "rpm", "mt", "mm",
    "watt", "hrs", "hours", "eur", "euro", "usd", "gbp", "chf",
];

fn follows_label(before: &str) -> bool {
    // As long as the longest label, and what may stand after it.
    let from = before.char_indices().rev().nth(20).map_or(0, |(at, _)| at);
    let last = before.get(from..).unwrap_or_default().to_lowercase();
    let last = format!(" {}", last.trim_end_matches([' ', ':', '#', '.']));
    PART_LABELS.iter().any(|label| last.ends_with(label))
}

fn is_amount(after: &str) -> bool {
    if after.starts_with(char::is_alphanumeric) {
        return true;
    }
    let after = after.trim_start_matches(' ');
    let word: String = after
        .chars()
        .take_while(|c| c.is_alphabetic())
        .take(10)
        .flat_map(char::to_lowercase)
        .collect();
    after.starts_with(['€', '$', '£']) || UNITS.contains(&word.as_str())
}

fn phone(text: &str, groups: &[Group<'_>]) -> Option<(Range<usize>, Shape)> {
    let first = groups.first()?;
    let length = first.at.len();
    let digits = text.get(first.at.clone())?;
    let before = text.get(..first.at.start)?;
    let glued = |text: &str| text.ends_with(char::is_alphanumeric);
    if glued(before) {
        return None;
    }
    // In "5600X+3060" the + stands between two parts.
    let plus = before.strip_suffix('+').is_some_and(|before| !glued(before));
    let bracket = before.ends_with('(')
        && groups.get(1).is_some_and(|second| second.gap.starts_with(')'));
    let start = first.at.start - usize::from(plus || bracket);

    let dashed = groups.get(1..3).is_some_and(|others| {
        others.iter().all(|group| matches!(group.gap, "-" | "." | "\u{2011}"))
    });
    let american = shaped(groups, &[3, 3, 4]);
    let clear = if plus {
        adds_up(text, groups, &(8..16))
    } else if digits.starts_with('0') && (3..=5).contains(&length) {
        adds_up(text, groups, &(10..16))
    } else if digits.starts_with('0') && length == 2 {
        // Only as France, the Netherlands and Australia write them, or a date and a
        // price would do.
        [&[2, 2, 2, 2, 2][..], &[2, 8], &[2, 4, 4]]
            .into_iter()
            .find_map(|lengths| shaped(groups, lengths))
    } else {
        american.filter(|_| bracket || dashed)
    };
    let vague = american.or_else(|| {
        let abroad = digits.starts_with("00") && (12..=15).contains(&length);
        (matches!(length, 10 | 11) || abroad).then_some(first.at.end)
    });

    let shape = if clear.is_some() && !follows_label(before) {
        Shape::Clear
    } else {
        Shape::Vague
    };
    let end = clear.or(vague)?;
    (!is_amount(text.get(end..)?)).then_some((start..end, shape))
}

fn phones(text: &str) -> Vec<(Range<usize>, Shape)> {
    let groups = groups(text);
    let mut found: Vec<(Range<usize>, Shape)> = Vec::new();
    for (index, first) in groups.iter().enumerate() {
        if found.last().is_some_and(|(last, _)| first.at.start < last.end) {
            continue;
        }
        found.extend(phone(text, groups.get(index..).unwrap_or_default()));
    }
    found
}

#[must_use]
pub fn has_email(text: &str) -> bool {
    !emails(text).is_empty()
}

#[must_use]
pub fn has_phone(text: &str) -> bool {
    phones(text).iter().any(|(_, shape)| *shape == Shape::Clear)
}

#[must_use]
pub fn may_have_phone(text: &str) -> bool {
    !phones(text).is_empty()
}

#[must_use]
pub fn redact(text: &str) -> String {
    let mut hidden: Vec<(Range<usize>, &str)> =
        emails(text).into_iter().map(|at| (at, "[email]")).collect();
    hidden.extend(phones(text).into_iter().map(|(at, _)| (at, "[phone]")));
    hidden.sort_by_key(|(at, _)| at.start);

    let mut out = String::with_capacity(text.len());
    let mut end = 0;
    for (at, label) in hidden {
        // A number and an address can share digits.
        if at.start < end {
            end = end.max(at.end);
            continue;
        }
        out.push_str(text.get(end..at.start).unwrap_or_default());
        out.push_str(label);
        end = at.end;
    }
    out.push_str(text.get(end..).unwrap_or_default());
    out
}
