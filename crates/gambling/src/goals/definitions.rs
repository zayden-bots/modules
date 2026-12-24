use std::collections::HashMap;
use std::sync::LazyLock;

use rand::rng;
use rand::seq::IteratorRandom;
use zayden_core::FormatNum;

use super::Draw;
use crate::GamblingGoalsRow;
use crate::events::Event;
use crate::shop::LOTTO_TICKET;

#[derive(Clone, Copy)]
pub struct GoalDefinition {
    pub id: &'static str,
    pub target: fn(&Draw) -> i64,
    pub description: fn(i64) -> String,
    pub update_fn: fn(&mut GamblingGoalsRow, &Event),
    /// Drawn only where someone already has this stat.
    pub needs: Option<&'static str>,
}

impl GoalDefinition {
    const fn new(id: &'static str) -> Self {
        Self {
            id,
            target: |_| 1,
            description: |_| String::new(),
            update_fn: |_, _| {},
            needs: None,
        }
    }

    const fn set_target(mut self, f: fn(&Draw) -> i64) -> Self {
        self.target = f;
        self
    }

    const fn set_description(mut self, f: fn(i64) -> String) -> Self {
        self.description = f;
        self
    }

    const fn set_update_fn(mut self, f: fn(&mut GamblingGoalsRow, &Event)) -> Self {
        self.update_fn = f;
        self
    }

    const fn set_needs(mut self, stat: &'static str) -> Self {
        self.needs = Some(stat);
        self
    }
}

const LOTTO: GoalDefinition = GoalDefinition::new("lotto")
    .set_target(|_| rand::random_range(1..=3))
    .set_description(|t| format!("Buy {t} lottery ticket"))
    .set_update_fn(|goal, event| {
        if let Event::ShopPurchase(purchase) = event
            && purchase.item_id == LOTTO_TICKET.id
        {
            goal.set_completed();
        }
    });

const GIFT: GoalDefinition = GoalDefinition::new("gift")
    .set_description(|_| String::from("Send a gift"))
    .set_update_fn(|goal, event| {
        if let Event::Send(event) = event
            && event.amount >= 2500
        {
            goal.set_completed();
        }
    });

const WIN_10: GoalDefinition = GoalDefinition::new("win_10")
    .set_target(|_| rand::random_range(7..=10))
    .set_description(|t| format!("Win {t} times"))
    .set_update_fn(|goal, event| {
        let won = match event {
            Event::Game(event) => event.win,
            Event::Answer(_) | Event::Won(_) => true,
            Event::ShopPurchase(_)
            | Event::Send(_)
            | Event::Work(_)
            | Event::Counted(_) => false,
        };
        if won {
            goal.update_progress(1);
        }
    });

const HIGHERLOWER: GoalDefinition = GoalDefinition::new("higherlower")
    .set_target(|_| rand::random_range(6..=10))
    .set_description(|t| format!("Hit a streak of {t}x on Higher or Lower"))
    .set_update_fn(|goal, event| {
        if let Event::Game(event) = event
            && event.game_id == "higherorlower"
        {
            goal.progress = (event.payout / 1000).min(goal.target);
        }
    });

const WIN_MAX_BET: GoalDefinition = GoalDefinition::new("winmaxbet")
    .set_target(|draw| draw.max_bet.min(draw.coins))
    .set_description(|t| format!("Win {} coins", t.format()))
    .set_update_fn(|goal, event| {
        if let Event::Game(event) = event
            && event.win
        {
            goal.update_progress(event.bet);
        }
    });

const WIN_3_ROW: GoalDefinition = GoalDefinition::new("win3row")
    .set_target(|_| 3)
    .set_description(|_| String::from("Win 3 times in a row"))
    .set_update_fn(|goal, event| {
        if let Event::Game(event) = event {
            if event.win {
                goal.update_progress(1);
            } else {
                goal.reset_progress();
            }
        }
    });

const ALL_IN: GoalDefinition = GoalDefinition::new("allin")
    .set_target(|draw| draw.coins.max(1000).min(draw.max_bet))
    .set_description(|t| format!("Go all in ({})", t.format()))
    .set_update_fn(|goal, event| {
        // One bet has to reach the target; smaller ones don't add up.
        if let Event::Game(event) = event
            && event.bet >= goal.target
        {
            goal.set_completed();
        }
    });

const SEND_COINS: GoalDefinition = GoalDefinition::new("sendcoins")
    .set_target(|draw| (draw.coins / 10).min(draw.max_bet / 10).max(2500))
    .set_description(|t| format!("Send coins ({})", t.format()))
    .set_update_fn(|goal, event| {
        if let Event::Send(event) = event {
            goal.update_progress(event.amount);
        }
    });

const WORK: GoalDefinition = GoalDefinition::new("work")
    .set_target(|_| rand::random_range(3..=7))
    .set_description(|t| format!("Work or Dig {t}x times"))
    .set_update_fn(|goal, event| {
        if let Event::Work(_) = event {
            goal.update_progress(1);
        }
    });

const TRIVIA: GoalDefinition = GoalDefinition::new("trivia")
    .set_target(|_| rand::random_range(3..=5))
    .set_description(|t| format!("Answer {t} trivia questions"))
    .set_needs("party.trivia")
    .set_update_fn(|goal, event| {
        if let Event::Answer(_) = event {
            goal.update_progress(1);
        }
    });

const COUNT: GoalDefinition = GoalDefinition::new("count")
    .set_target(|_| rand::random_range(20..=40))
    .set_description(|t| format!("Count {t} numbers"))
    .set_needs("counting.counts")
    .set_update_fn(|goal, event| {
        if let Event::Counted(_) = event {
            goal.update_progress(1);
        }
    });

pub struct GoalRegistry(HashMap<&'static str, GoalDefinition>);

impl GoalRegistry {
    pub fn new(goals: impl IntoIterator<Item = GoalDefinition>) -> Self {
        Self(goals.into_iter().map(|goal| (goal.id, goal)).collect())
    }

    #[must_use]
    pub fn get_definition(&self, id: &str) -> Option<GoalDefinition> {
        self.0.get(id).copied()
    }

    /// Goals that aren't drawn everywhere, with the stat each one needs.
    pub fn optional(&self) -> impl Iterator<Item = (&'static str, &'static str)> {
        self.0.values().filter_map(|goal| Some((goal.id, goal.needs?)))
    }

    /// `available` names the optional goals that may be drawn.
    #[must_use]
    pub fn select_daily_goal(&self, available: &[&str]) -> Vec<GoalDefinition> {
        self.0
            .values()
            .filter(|goal| goal.needs.is_none() || available.contains(&goal.id))
            .copied()
            .sample(&mut rng(), 3)
    }
}

pub static GOAL_REGISTRY: LazyLock<GoalRegistry> = LazyLock::new(|| {
    GoalRegistry::new([
        LOTTO,
        GIFT,
        WIN_10,
        HIGHERLOWER,
        WIN_MAX_BET,
        WIN_3_ROW,
        ALL_IN,
        SEND_COINS,
        WORK,
        TRIVIA,
        COUNT,
    ])
});
