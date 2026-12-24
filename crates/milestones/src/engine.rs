use std::collections::HashSet;

use contracts::StatRef;
use contracts::eligibility::RewardRules;
use jiff::Timestamp;
use serenity::all::UserId;
use sqlx::PgConnection;
use zayden_app::role_grants::{self, RuleRef, Source};
use zayden_core::{as_i64, as_u64};

use crate::tasks::{self, MemberPayload};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Rule {
    id: i64,
    threshold: i64,
    role_id: i64,
    sticky: bool,
}

/// The rules on one stat, locked until the transaction ends. Whoever holds them is
/// the only one deciding, so read values after locking: an older value would undo a
/// newer decision.
#[derive(Debug)]
pub struct Rules<'a> {
    of: StatRef<'a>,
    rules: Vec<Rule>,
}

impl<'a> Rules<'a> {
    /// `None` when nothing depends on the stat.
    pub async fn lock(
        conn: &mut PgConnection,
        of: StatRef<'a>,
    ) -> sqlx::Result<Option<Self>> {
        let rules = sqlx::query_as!(
            Rule,
            "SELECT id, threshold, role_id, sticky FROM milestone_rules
             WHERE guild_id = $1 AND slot = $2 AND stat = $3
             ORDER BY id
             FOR NO KEY UPDATE",
            as_i64(of.guild.get()),
            of.slot.as_str(),
            of.stat
        )
        .fetch_all(conn)
        .await?;
        Ok((!rules.is_empty()).then_some(Self { of, rules }))
    }

    #[must_use]
    pub fn lowest(&self) -> i64 {
        self.rules.iter().map(|rule| rule.threshold).min().unwrap_or(i64::MAX)
    }

    /// One answer per rule: whether a member with `value` should have its role.
    fn wanted(&self, value: i64) -> impl Iterator<Item = bool> {
        let highest = self
            .rules
            .iter()
            .map(|rule| rule.threshold)
            .filter(|threshold| *threshold <= value)
            .max();
        self.rules.iter().map(move |rule| {
            rule.threshold <= value
                && (rule.sticky || Some(rule.threshold) == highest)
        })
    }

    async fn held(
        &self,
        conn: &mut PgConnection,
        users: &[i64],
        rules: &[String],
    ) -> sqlx::Result<HashSet<(i64, String)>> {
        let rows = sqlx::query!(
            "SELECT user_id, rule FROM role_grants
             WHERE guild_id = $1 AND slot = $2 AND source = $3
               AND user_id = ANY($4) AND rule = ANY($5)",
            as_i64(self.of.guild.get()),
            self.of.slot.as_str(),
            Source::Milestone.as_str(),
            users,
            rules
        )
        .fetch_all(conn)
        .await?;
        Ok(rows.into_iter().map(|row| (row.user_id, row.rule)).collect())
    }

    /// Brings the grants of `members`, given with their current values, in line with
    /// the rules. Accounts too young for this server keep what they have and are
    /// looked at again later.
    pub async fn apply(
        &self,
        conn: &mut PgConnection,
        members: &[(i64, i64)],
        now: Timestamp,
    ) -> sqlx::Result<()> {
        let (guild, slot) = (as_i64(self.of.guild.get()), self.of.slot);
        let names: Vec<String> =
            self.rules.iter().map(|rule| rule.id.to_string()).collect();
        let users: Vec<i64> = members.iter().map(|(user, _)| *user).collect();
        let held = self.held(conn, &users, &names).await?;
        let rewards = RewardRules::load(&mut *conn, guild).await?;
        let newest = rewards.newest_eligible(now);

        let mut gained = vec![Vec::new(); self.rules.len()];
        let mut young = Vec::new();
        for (user, value) in members {
            if *user > newest {
                if self.wanted(*value).any(|wanted| wanted) {
                    young.push(*user);
                }
                continue;
            }

            let mut lost = Vec::new();
            for ((wanted, name), gained) in
                self.wanted(*value).zip(&names).zip(&mut gained)
            {
                match (wanted, held.contains(&(*user, name.clone()))) {
                    (true, false) => gained.push(*user),
                    (false, true) => lost.push(name.clone()),
                    (true, true) | (false, false) => {},
                }
            }
            role_grants::release_member(
                conn,
                guild,
                slot,
                Source::Milestone,
                &lost,
                *user,
            )
            .await?;
        }

        for ((rule, name), users) in self.rules.iter().zip(&names).zip(&gained) {
            if !users.is_empty() {
                let source = Source::Milestone;
                let rule_ref = RuleRef { guild, slot, source, rule: name };
                role_grants::add(conn, rule_ref, rule.role_id, users).await?;
            }
        }
        for user in young {
            let payload = MemberPayload {
                guild,
                user,
                stat: self.of.stat.to_owned(),
                attempt: 0,
            };
            let old_enough = rewards.eligible_at(UserId::new(as_u64(user)));
            let run_at = tasks::next_look(old_enough, now);
            tasks::queue_member(conn, slot, &payload, run_at).await?;
        }
        Ok(())
    }
}
