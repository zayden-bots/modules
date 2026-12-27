use std::borrow::Cow;

use serenity::all::{
    CreateCheckboxGroup,
    CreateCheckboxGroupOption,
    CreateFileUpload,
    CreateInputText,
    CreateLabel,
    CreateModal,
    CreateModalComponent,
    CreateRadioGroup,
    CreateRadioGroupOption,
    CreateSelectMenu,
    CreateSelectMenuKind,
    InputTextStyle,
};

use crate::fields::{
    Details,
    HAS_DRIVES,
    ITEM,
    Kind,
    LOCAL_PICKUP,
    MAX_CONDITION,
    MAX_COUNTRY,
    MAX_FILES,
    MAX_ITEM,
    MAX_LINK,
    MAX_SHIPS_TO,
    Payer,
    SHIPS_TO,
    Terms,
    VIDEO_LINK,
    WIPED,
};
use crate::ids;

pub mod input {
    pub const ITEM: &str = "item";
    pub const CONDITION: &str = "condition";
    pub const PRICE: &str = "price";
    pub const COUNTRY: &str = "country";
    pub const SHIPS_TO: &str = "ships_to";
    pub const PAYER: &str = "payer";
    pub const OPTIONS: &str = "options";
    pub const FILES: &str = "files";
    pub const LINK: &str = "link";
    pub const RULES: &str = "rules";
    pub const PARTNER: &str = "partner";
    pub const EVERYTHING: &str = "everything";
    pub const REASON: &str = "reason";
}

pub const YES: &str = "yes";
pub const NO: &str = "no";
const MAX_REASON: u16 = 1000;

const VIDEO_RULE: &str = "The item is mine and the video shows it.";
const RULES: [&str; 3] = [
    "I make deals in the thread. DMs are for addresses and payment details.",
    "Shipped items are paid with PayPal Goods & Services only.",
    "This server verifies nothing. I deal at my own risk.",
];

#[must_use]
pub fn rules(kind: Kind) -> Vec<(&'static str, &'static str)> {
    let video = (kind != Kind::Buy).then_some(("video", VIDEO_RULE));
    let common = ["thread", "payment", "risk"].into_iter().zip(RULES);
    video.into_iter().chain(common).collect()
}

const fn labelled(label: CreateLabel<'_>) -> CreateModalComponent<'_> {
    CreateModalComponent::Label(label)
}

fn text<'a>(
    style: InputTextStyle,
    id: &'static str,
    label: &'static str,
    max: u16,
    value: &'a str,
) -> CreateModalComponent<'a> {
    let mut input = CreateInputText::new(style, id).max_length(max);
    // An empty value would hide the placeholder on some clients.
    if !value.is_empty() {
        input = input.value(value);
    }
    if id == input::COUNTRY {
        input = input.placeholder("Germany or DE");
    }
    labelled(CreateLabel::input_text(label, input))
}

fn item(details: &Details) -> CreateModalComponent<'_> {
    let short = InputTextStyle::Short;
    text(short, input::ITEM, ITEM, MAX_ITEM, &details.item)
}

fn condition(kind: Kind, details: &Details) -> CreateModalComponent<'_> {
    let (style, label) = (InputTextStyle::Paragraph, kind.labels().condition);
    text(style, input::CONDITION, label, MAX_CONDITION, &details.condition)
}

fn price(kind: Kind, details: &Details) -> CreateModalComponent<'_> {
    let style = match kind {
        Kind::Sell | Kind::Trade => InputTextStyle::Paragraph,
        Kind::Buy => InputTextStyle::Short,
    };
    let label = kind.labels().price;
    text(style, input::PRICE, label, kind.max_price(), &details.price)
}

fn country(kind: Kind, details: &Details) -> CreateModalComponent<'_> {
    let (style, label) = (InputTextStyle::Short, kind.labels().country);
    text(style, input::COUNTRY, label, MAX_COUNTRY, &details.country)
}

fn ships_to(details: &Details) -> CreateModalComponent<'_> {
    let short = InputTextStyle::Short;
    text(short, input::SHIPS_TO, SHIPS_TO, MAX_SHIPS_TO, &details.ships_to)
}

fn payer<'a>(chosen: Option<Payer>) -> CreateModalComponent<'a> {
    let options: Vec<_> = Payer::ALL
        .into_iter()
        .map(|payer| {
            CreateRadioGroupOption::new(payer.label(), payer.as_str())
                .default_selection(chosen == Some(payer))
        })
        .collect();
    labelled(CreateLabel::radio_group(
        "Who pays for shipping?",
        CreateRadioGroup::new(input::PAYER, options).required(true),
    ))
}

fn options<'a>(terms: Option<Terms>) -> CreateModalComponent<'a> {
    let pickup = terms.is_some_and(|terms| terms.local_pickup);
    let drives = terms.is_some_and(|terms| terms.has_drives);
    let options: Vec<_> = [
        (LOCAL_PICKUP, "Local pickup is possible", pickup),
        (HAS_DRIVES, "Drives are included", drives),
        (WIPED, "Drives are wiped", drives),
    ]
    .into_iter()
    .map(|(value, label, ticked)| {
        CreateCheckboxGroupOption::new(label, value).default_selection(ticked)
    })
    .collect();
    labelled(CreateLabel::checkbox_group(
        "Options",
        CreateCheckboxGroup::new(input::OPTIONS, options)
            .min_values(0)
            .required(false),
    ))
}

fn agreement<'a>(kind: Kind) -> CreateModalComponent<'a> {
    let options: Vec<_> = rules(kind)
        .into_iter()
        .map(|(value, label)| CreateCheckboxGroupOption::new(label, value))
        .collect();
    let all = u8::try_from(options.len()).unwrap_or(u8::MAX);
    labelled(CreateLabel::checkbox_group(
        "Rules",
        CreateCheckboxGroup::new(input::RULES, options)
            .min_values(all)
            .max_values(all)
            .required(true),
    ))
}

const fn heading(kind: Kind) -> &'static str {
    match kind {
        Kind::Sell => "Sell an item",
        Kind::Trade => "Trade an item",
        Kind::Buy => "Look for an item",
    }
}

pub fn details(kind: Kind, now: &Details) -> CreateModal<'_> {
    let last = if kind == Kind::Buy { agreement(kind) } else { ships_to(now) };
    CreateModal::new(format!("{}{}", ids::DETAILS, kind.as_str()), heading(kind))
        .components(vec![
            item(now),
            condition(kind, now),
            price(kind, now),
            country(kind, now),
            last,
        ])
}

pub fn media(kind: Kind) -> CreateModal<'static> {
    // Phones handle these groups better than single extensions.
    let types = vec![Cow::Borrowed("video"), Cow::Borrowed("image")];
    let files = CreateFileUpload::new(input::FILES)
        .min_values(0)
        .max_values(MAX_FILES)
        .required(false)
        .file_types(types);
    let link = CreateInputText::new(InputTextStyle::Short, input::LINK)
        .max_length(MAX_LINK)
        .required(false)
        .placeholder("https://");

    CreateModal::new(format!("{}{}", ids::MEDIA, kind.as_str()), "Add a video").components(vec![
        payer(None),
        options(None),
        labelled(
            CreateLabel::file_upload("Video and photos", files).description(
                "The video up to 20 MB, the rest up to 20 MB together. With drives, add a SMART screenshot.",
            ),
        ),
        labelled(
            CreateLabel::input_text(VIDEO_LINK, link)
                .description("Only if the video isn't one of the files."),
        ),
        agreement(kind),
    ])
}

pub fn edit(
    listing: i64,
    kind: Kind,
    now: &Details,
    terms: Option<Terms>,
) -> CreateModal<'_> {
    let components = match kind {
        Kind::Sell | Kind::Trade => vec![
            condition(kind, now),
            price(kind, now),
            ships_to(now),
            payer(terms.map(|terms| terms.payer)),
            options(terms),
        ],
        Kind::Buy => vec![
            item(now),
            condition(kind, now),
            price(kind, now),
            country(kind, now),
        ],
    };
    CreateModal::new(format!("{}{listing}", ids::EDIT), "Edit your post")
        .components(components)
}

pub fn sold(listing: i64, kind: Kind) -> CreateModal<'static> {
    let (title, partner) = match kind {
        Kind::Sell => ("Sold", "Who bought it?"),
        Kind::Trade => ("Traded", "Who did you trade with?"),
        Kind::Buy => ("Bought", "Who sold it to you?"),
    };
    let menu = CreateSelectMenu::new(input::PARTNER, CreateSelectMenuKind::User {
        default_users: None,
    });
    let everything = CreateRadioGroup::new(input::EVERYTHING, vec![
        CreateRadioGroupOption::new("Yes, everything", YES),
        CreateRadioGroupOption::new("No, there is more", NO),
    ])
    .required(true);

    CreateModal::new(format!("{}{listing}", ids::SOLD), title).components(vec![
        labelled(CreateLabel::select_menu(partner, menu).description(
            "They need to have pressed \"I'm interested\" on this post.",
        )),
        labelled(CreateLabel::radio_group("Was that everything?", everything)),
    ])
}

pub fn report() -> CreateModal<'static> {
    let reason = CreateInputText::new(InputTextStyle::Paragraph, input::REASON)
        .max_length(MAX_REASON);
    CreateModal::new(ids::REPORT, "Report this post").components(vec![labelled(
        CreateLabel::input_text("What is wrong?", reason)
            .description("Only the moderators see this."),
    )])
}
