use serenity::all::Permissions;
use zayden_core::{GroupDef, Umbrella};

pub static TOP: Umbrella = Umbrella {
    name: "top",
    description: "See who's on top.",
    default_permissions: None,
    groups: &[],
};

pub static ME: Umbrella = Umbrella {
    name: "me",
    description: "Your stats and profile.",
    default_permissions: None,
    groups: &[],
};

pub static PLAY: Umbrella = Umbrella {
    name: "play",
    description: "Start a game.",
    default_permissions: None,
    groups: &[
        GroupDef { name: "casino", description: "Casino games for coins." },
        GroupDef { name: "arcade", description: "Word games." },
        GroupDef { name: "party", description: "Party prompts and trivia." },
        GroupDef { name: "jellyfin", description: "Movie and show games." },
    ],
};

pub static ECONOMY: Umbrella = Umbrella {
    name: "economy",
    description: "Earn, spend and share coins.",
    default_permissions: None,
    groups: &[],
};

pub static FUN: Umbrella = Umbrella {
    name: "fun",
    description: "Quick toys and jokes.",
    default_permissions: None,
    groups: &[],
};

pub static MODERATOR: Umbrella = Umbrella {
    name: "moderator",
    description: "Warnings, restrictions, logs and rules.",
    default_permissions: Some(Permissions::MODERATE_MEMBERS),
    groups: &[GroupDef {
        name: "market",
        description: "Marketplace posts and trades.",
    }],
};

pub static ADMIN: Umbrella = Umbrella {
    name: "admin",
    description: "Set up this server's features.",
    default_permissions: Some(Permissions::MANAGE_GUILD),
    groups: &[
        GroupDef { name: "verify", description: "Member verification." },
        GroupDef { name: "milestones", description: "Roles for reaching a goal." },
    ],
};
