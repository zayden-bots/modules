#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Style {
    Anime,
    Irl,
}

impl Style {
    pub const ALL: [Self; 2] = [Self::Anime, Self::Irl];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Anime => "anime",
            Self::Irl => "irl",
        }
    }

    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|style| style.name().eq_ignore_ascii_case(name))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Provider {
    NekosBest,
    PurrbotSfw,
    PurrbotNsfw,
    Nekobot,
    NekosLife,
    NsfwHub,
    SexCom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Source {
    pub provider: Provider,
    pub path: &'static str,
    pub style: Style,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Action {
    pub name: &'static str,
    pub template: &'static str,
    pub sources: &'static [Source],
    pub pool: bool,
}

impl Action {
    #[must_use]
    pub fn has_style(&self, style: Style) -> bool {
        self.sources.iter().any(|source| source.style == style)
    }
}

pub const NEKOBOT_BANNED: [&str; 2] = ["kanna", "lolice"];
pub const NEKOBOT_TYPES: &[&str] = &[
    "hentai", "hneko", "hkitsune", "hmidriff", "hass", "hthigh", "hboobs", "hanal",
    "yaoi", "paizuri", "tentacle", "pgif", "4k", "gonewild", "ass", "pussy",
    "thigh", "boobs", "anal",
];

pub const NEKOBOT_IRL: &[&str] =
    &["pgif", "4k", "gonewild", "ass", "pussy", "thigh", "boobs", "anal"];
// 57 = Celebrity: likely non-consensual or faked imagery.
pub const SEXCOM_BANNED: [&str; 1] = ["57"];
pub const SEXCOM_TAGS: &[&str] = &[
    "straight/135",
    "straight/42",
    "straight/77",
    "straight/8",
    "gay/135",
    "straight/158",
    "straight/163",
    "straight/90",
    "straight/254",
];
pub const NSFWHUB_BANNED: [&str; 2] = ["tiny", "extreme"];
pub const NSFWHUB_TYPES: &[&str] = &[
    "fuck",
    "suck",
    "cum",
    "anal",
    "lick",
    "gay",
    "finger",
    "dick",
    "phgif",
    "boobs",
    "ass",
    "pussy",
    "sixtynine",
    "dp",
    "pegged",
    "toys",
];

const fn nb(path: &'static str) -> Source {
    Source { provider: Provider::NekosBest, path, style: Style::Anime }
}

const fn ps(path: &'static str) -> Source {
    Source { provider: Provider::PurrbotSfw, path, style: Style::Anime }
}

const fn pn(path: &'static str) -> Source {
    Source { provider: Provider::PurrbotNsfw, path, style: Style::Anime }
}

const fn nk(path: &'static str) -> Source {
    Source { provider: Provider::Nekobot, path, style: Style::Anime }
}

const fn nkr(path: &'static str) -> Source {
    Source { provider: Provider::Nekobot, path, style: Style::Irl }
}

const fn nh(path: &'static str) -> Source {
    Source { provider: Provider::NsfwHub, path, style: Style::Irl }
}

const fn sx(path: &'static str) -> Source {
    Source { provider: Provider::SexCom, path, style: Style::Irl }
}

const fn nl(path: &'static str) -> Source {
    Source { provider: Provider::NekosLife, path, style: Style::Anime }
}

macro_rules! teen {
    ($name:literal, $template:literal) => {
        Action {
            name: $name,
            template: $template,
            sources: &[nb($name)],
            pool: false,
        }
    };
    ($name:literal, $template:literal, both) => {
        Action {
            name: $name,
            template: $template,
            sources: &[nb($name), ps($name)],
            pool: false,
        }
    };
}

macro_rules! adult {
    ($name:literal, $template:literal, $pool:literal, [$($source:expr),+]) => {
        Action {
            name: $name,
            template: $template,
            sources: &[$($source),+],
            pool: $pool,
        }
    };
}

pub const TEEN: &[Action] = &[
    teen!("angry", "$actor is angry at $target", both),
    teen!("baka", "$actor calls $target a baka"),
    teen!("bite", "$actor bites $target", both),
    teen!("bleh", "$actor sticks their tongue out at $target"),
    teen!("blowkiss", "$actor blows $target a kiss"),
    teen!("blush", "$actor blushes at $target", both),
    teen!("bonk", "$actor bonks $target"),
    teen!("bored", "$actor is bored with $target"),
    teen!("carry", "$actor carries $target"),
    teen!("clap", "$actor claps for $target"),
    teen!("confused", "$actor is confused by $target"),
    teen!("cry", "$actor cries on $target", both),
    teen!("cuddle", "$actor cuddles $target", both),
    teen!("dance", "$actor dances with $target", both),
    teen!("facepalm", "$actor facepalms at $target"),
    teen!("feed", "$actor feeds $target"),
    teen!("handhold", "$actor holds hands with $target"),
    teen!("handshake", "$actor shakes hands with $target"),
    teen!("happy", "$actor is happy to see $target"),
    teen!("highfive", "$actor high-fives $target"),
    teen!("hug", "$actor hugs $target", both),
    teen!("kabedon", "$actor pins $target to the wall"),
    teen!("kick", "$actor kicks $target"),
    teen!("kiss", "$actor kisses $target", both),
    teen!("lappillow", "$actor gives $target a lap pillow"),
    teen!("laugh", "$actor laughs at $target"),
    teen!("lurk", "$actor lurks behind $target"),
    teen!("nod", "$actor nods at $target"),
    teen!("nom", "$actor noms $target"),
    teen!("nope", "$actor says nope to $target"),
    teen!("nya", "$actor nyas at $target"),
    teen!("pat", "$actor pats $target", both),
    teen!("peck", "$actor gives $target a peck"),
    teen!("poke", "$actor pokes $target", both),
    teen!("pout", "$actor pouts at $target", both),
    teen!("punch", "$actor punches $target"),
    teen!("run", "$actor runs from $target"),
    teen!("salute", "$actor salutes $target"),
    teen!("shake", "$actor shakes $target"),
    teen!("shoot", "$actor shoots $target"),
    teen!("shocked", "$actor is shocked by $target"),
    teen!("shrug", "$actor shrugs at $target"),
    teen!("sip", "$actor sips tea at $target"),
    teen!("slap", "$actor slaps $target", both),
    teen!("sleep", "$actor falls asleep on $target"),
    teen!("smile", "$actor smiles at $target", both),
    teen!("smug", "$actor looks smug at $target"),
    teen!("spin", "$actor spins $target"),
    teen!("stare", "$actor stares at $target"),
    teen!("tableflip", "$actor flips a table at $target"),
    teen!("teehee", "$actor teehees at $target"),
    teen!("think", "$actor thinks about $target"),
    teen!("thumbsup", "$actor gives $target a thumbs up"),
    teen!("tickle", "$actor tickles $target", both),
    teen!("wag", "$actor wags at $target"),
    teen!("wave", "$actor waves at $target"),
    teen!("wink", "$actor winks at $target"),
    teen!("yawn", "$actor yawns at $target"),
    teen!("yeet", "$actor yeets $target"),
];

pub const ADULT: &[Action] = &[
    adult!("fuck", "$actor fucks $target", false, [
        pn("fuck"),
        nh("fuck"),
        sx("straight/135")
    ]),
    adult!("blowjob", "$actor gives $target a blowjob", false, [
        pn("blowjob"),
        nh("suck"),
        sx("straight/42")
    ]),
    adult!("cum", "$actor cums on $target", false, [
        pn("cum"),
        nh("cum"),
        sx("straight/77")
    ]),
    adult!("anal", "$actor takes $target from behind", true, [
        pn("anal"),
        nk("hanal"),
        nh("anal"),
        sx("straight/8")
    ]),
    adult!("pussylick", "$actor goes down on $target", false, [
        pn("pussylick"),
        nh("lick")
    ]),
    adult!("threesome_fff", "$actor pulls $target into a threesome", false, [pn(
        "threesome_fff"
    )]),
    adult!("threesome_ffm", "$actor pulls $target into a threesome", false, [pn(
        "threesome_ffm"
    )]),
    adult!("threesome_mmf", "$actor pulls $target into a threesome", false, [pn(
        "threesome_mmf"
    )]),
    adult!("yaoi", "$actor gets steamy with $target", true, [
        pn("yaoi"),
        nk("yaoi"),
        nh("gay"),
        sx("gay/135")
    ]),
    adult!("yuri", "$actor gets steamy with $target", false, [
        pn("yuri"),
        sx("straight/158")
    ]),
    adult!("solo", "$actor thinks about $target alone", false, [
        pn("solo"),
        nh("finger"),
        sx("straight/163")
    ]),
    adult!("solo_male", "$actor thinks about $target alone", false, [
        pn("solo_male"),
        nh("dick")
    ]),
    adult!("spank", "$actor spanks $target", false, [nl("spank")]),
    adult!("lewd", "$actor gets lewd with $target", true, [
        nl("lewd"),
        pn("neko"),
        nk("hentai"),
        nk("hneko"),
        nk("hkitsune"),
        nk("hmidriff"),
        nk("hass"),
        nk("hthigh"),
        nk("hboobs")
    ]),
    adult!("paizuri", "$actor gives $target a paizuri", false, [nk("paizuri")]),
    adult!("tentacle", "$actor sics tentacles on $target", false, [nk("tentacle")]),
    adult!("flash", "$actor flashes $target", true, [
        nkr("pgif"),
        nkr("4k"),
        nkr("gonewild"),
        nkr("ass"),
        nkr("pussy"),
        nkr("thigh"),
        nkr("boobs"),
        nkr("anal"),
        nh("phgif"),
        nh("boobs"),
        nh("ass"),
        nh("pussy")
    ]),
    adult!("sixtynine", "$actor sixty-nines with $target", false, [nh("sixtynine")]),
    adult!("dp", "$actor double-teams $target", false, [
        nh("dp"),
        sx("straight/90")
    ]),
    adult!("peg", "$actor pegs $target", false, [nh("pegged")]),
    adult!("toy", "$actor plays with toys on $target", false, [
        nh("toys"),
        sx("straight/254")
    ]),
];
