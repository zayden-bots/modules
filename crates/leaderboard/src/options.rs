use contracts::{BoardDef, BoardGroup, BoardPeriod, ScopeKind};
use serenity::all::{CommandOptionType, CreateCommandOption, ResolvedOption, User};
use zayden_core::{optional_option, parse_options};

use crate::error::{LeaderboardError, Result};

const SCOPES: [ScopeKind; 3] =
    [ScopeKind::Server, ScopeKind::Channel, ScopeKind::Global];
const PERIODS: [BoardPeriod; 3] =
    [BoardPeriod::All, BoardPeriod::Week, BoardPeriod::Month];

pub(crate) const fn scope_label(scope: ScopeKind) -> &'static str {
    match scope {
        ScopeKind::Server => "This server",
        ScopeKind::Channel => "This channel",
        ScopeKind::Global => "Global",
    }
}

const fn scope_value(scope: ScopeKind) -> &'static str {
    match scope {
        ScopeKind::Server => "server",
        ScopeKind::Channel => "channel",
        ScopeKind::Global => "global",
    }
}

pub(crate) const fn period_label(period: BoardPeriod) -> &'static str {
    match period {
        BoardPeriod::All => "All time",
        BoardPeriod::Week => "This week",
        BoardPeriod::Month => "This month",
    }
}

const fn period_value(period: BoardPeriod) -> &'static str {
    match period {
        BoardPeriod::All => "all",
        BoardPeriod::Week => "week",
        BoardPeriod::Month => "month",
    }
}

/// An optional string option, or `None` when there is nothing to choose between.
fn choice_option(
    name: &'static str,
    description: &'static str,
    choices: &[(&'static str, &'static str)],
) -> Option<CreateCommandOption<'static>> {
    (choices.len() > 1).then(|| {
        choices.iter().fold(
            CreateCommandOption::new(CommandOptionType::String, name, description),
            |option, (label, value)| option.add_string_choice(*label, *value),
        )
    })
}

pub fn definition(
    group: &BoardGroup,
    boards: &[BoardDef],
) -> CreateCommandOption<'static> {
    let which = if group.option == "game" { "Which game" } else { "Which board" };
    let choices: Vec<_> =
        boards.iter().map(|board| (board.label, board.choice)).collect();
    let scopes: Vec<_> = SCOPES
        .into_iter()
        .filter(|scope| boards.iter().any(|board| board.scopes.contains(scope)))
        .map(|scope| (scope_label(scope), scope_value(scope)))
        .collect();
    let periods: Vec<_> = PERIODS
        .into_iter()
        .filter(|period| boards.iter().any(|board| board.periods.contains(period)))
        .map(|period| (period_label(period), period_value(period)))
        .collect();
    let user = boards.iter().any(|board| board.ranks_users).then(|| {
        CreateCommandOption::new(
            CommandOptionType::User,
            "user",
            "Open the page this member is on",
        )
    });

    let options: Vec<_> = [
        choice_option(group.option, which, &choices),
        choice_option("scope", "Whose scores to show", &scopes),
        choice_option("period", "How far back to look", &periods),
        user,
    ]
    .into_iter()
    .flatten()
    .collect();

    CreateCommandOption::new(
        CommandOptionType::SubCommand,
        group.name,
        group.description,
    )
    .set_sub_options(options)
}

#[derive(Debug, Clone, Copy)]
pub struct Selection<'a> {
    pub board: &'static BoardDef,
    pub scope: ScopeKind,
    pub period: BoardPeriod,
    pub user: Option<&'a User>,
}

/// Reads the subcommand's own options, so pass them already stripped.
pub fn parse<'a>(
    group: &BoardGroup,
    boards: &'static [BoardDef],
    options: Vec<ResolvedOption<'a>>,
) -> Result<Selection<'a>> {
    let mut options = parse_options(options);

    // Discord only sends listed choices, so a miss means a stale definition.
    let board = optional_option::<&str, _>(&mut options, group.option)
        .map_or_else(
            || boards.first(),
            |choice| boards.iter().find(|board| board.choice == choice),
        )
        .ok_or(LeaderboardError::OutOfDate)?;
    let scope = optional_option::<&str, _>(&mut options, "scope")
        .map_or_else(
            || board.scopes.first().copied(),
            |value| SCOPES.into_iter().find(|scope| scope_value(*scope) == value),
        )
        .ok_or(LeaderboardError::OutOfDate)?;
    let period = optional_option::<&str, _>(&mut options, "period")
        .map_or_else(
            || board.periods.first().copied(),
            |value| {
                PERIODS.into_iter().find(|period| period_value(*period) == value)
            },
        )
        .ok_or(LeaderboardError::OutOfDate)?;
    let user = optional_option::<&User, _>(&mut options, "user");

    if !board.scopes.contains(&scope) {
        return Err(unsupported(board, board.scopes, scope_label));
    }
    if !board.periods.contains(&period) {
        return Err(unsupported(board, board.periods, period_label));
    }
    if user.is_some() && !board.ranks_users {
        return Err(LeaderboardError::NoMembers(board.label));
    }
    Ok(Selection { board, scope, period, user })
}

fn unsupported<T: Copy>(
    board: &BoardDef,
    supported: &[T],
    label: fn(T) -> &'static str,
) -> LeaderboardError {
    let supported: Vec<_> = supported.iter().map(|item| label(*item)).collect();
    LeaderboardError::Unsupported {
        label: board.label,
        supported: supported.join(", "),
    }
}
