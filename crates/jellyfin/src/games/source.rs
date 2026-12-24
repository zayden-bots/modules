use std::sync::Arc;

use async_trait::async_trait;
use contracts::trivia::{Ask, QuestionSource, SourceInfo, SourcedQuestion};
use contracts::{ContractError, privacy};
use jiff::ZonedDateTime;
use rand::seq::SliceRandom;
use serenity::all::{GuildId, Http, UserId};
use sqlx::PgPool;
use tracing::{debug, warn};
use zayden_core::as_u64;

use crate::games::question::{Title, facts, history};
use crate::privacy::TRIVIA_PRIVACY;
use crate::runtime::JellyfinRuntime;

static SOURCE: SourceInfo =
    SourceInfo { key: "jellyfin", label: "Movies and shows" };

#[derive(Debug, Clone, Copy)]
enum Kind {
    Year,
    Runtime,
    Watched,
}

pub struct JellyfinQuestions {
    runtime: Arc<JellyfinRuntime>,
}

impl JellyfinQuestions {
    #[must_use]
    pub const fn new(runtime: Arc<JellyfinRuntime>) -> Self {
        Self { runtime }
    }

    async fn library(&self, pool: &PgPool) -> sqlx::Result<Arc<[Title]>> {
        if let Some(titles) = self.runtime.caches.library.get(&()).await {
            return Ok(titles);
        }

        let titles: Arc<[Title]> = sqlx::query_as!(
            Title,
            r#"
            SELECT item_id, name, item_type = 'Movie' AS "film!",
                   production_year AS year, runtime_ticks
            FROM jellyfin_library_items
            WHERE item_type IN ('Movie', 'Series')
            ORDER BY item_id
            "#
        )
        .fetch_all(pool)
        .await?
        .into();

        // An index that hasn't filled yet mustn't stay empty here for an hour.
        if !titles.is_empty() {
            self.runtime.caches.library.insert((), Arc::clone(&titles)).await;
        }

        Ok(titles)
    }

    /// Anyone whose link, choice or membership can't be confirmed is left out.
    async fn watched(
        &self,
        ask: &Ask<'_>,
        titles: &[Title],
    ) -> Option<SourcedQuestion> {
        let mut people = match opted_in(&ask.app.db).await {
            Ok(people) => people,
            Err(error) => {
                warn!(%error, "jellyfin trivia: could not read who opted in");
                return None;
            },
        };
        people.shuffle(&mut rand::rng());

        for (user, jellyfin_user_id) in people {
            if !self.is_member(ask.http, ask.guild, user).await {
                continue;
            }

            let plays = match history::own_history(&self.runtime, &jellyfin_user_id)
                .await
            {
                Ok(plays) => plays,
                Err(error) => {
                    warn!(%error, %user, "jellyfin trivia: could not read history");
                    continue;
                },
            };

            let question =
                facts::watched(user, &plays, titles, ask.recent, &mut rand::rng());
            if question.is_some() {
                return question;
            }
        }

        None
    }

    async fn is_member(&self, http: &Http, guild: GuildId, user: UserId) -> bool {
        self.runtime
            .caches
            .members
            .get_with((guild, user), async {
                http.get_member(guild, user)
                    .await
                    .inspect_err(|error| {
                        debug!(%error, %guild, %user, "jellyfin trivia: not a member");
                    })
                    .is_ok()
            })
            .await
    }
}

#[async_trait]
impl QuestionSource for JellyfinQuestions {
    fn info(&self) -> &'static SourceInfo {
        &SOURCE
    }

    async fn question(
        &self,
        ask: &Ask<'_>,
    ) -> Result<Option<SourcedQuestion>, ContractError> {
        let titles = self.library(&ask.app.db).await?;
        if titles.is_empty() {
            return Ok(None);
        }

        let mut kinds = [Kind::Year, Kind::Runtime, Kind::Watched];
        kinds.shuffle(&mut rand::rng());

        for kind in kinds {
            let question = match kind {
                Kind::Year => facts::year(
                    &titles,
                    i32::from(ZonedDateTime::now().year()),
                    ask.recent,
                    &mut rand::rng(),
                ),
                Kind::Runtime => {
                    facts::runtime(&titles, ask.recent, &mut rand::rng())
                },
                Kind::Watched => self.watched(ask, &titles).await,
            };
            if question.is_some() {
                return Ok(question);
            }
        }

        Ok(None)
    }
}

/// Linked people who chose to be asked about, with their Jellyfin ids.
async fn opted_in(pool: &PgPool) -> Result<Vec<(UserId, String)>, ContractError> {
    let links: Vec<(UserId, String)> =
        sqlx::query!("SELECT user_id, jellyfin_user_id FROM jellyfin_users")
            .fetch_all(pool)
            .await?
            .into_iter()
            .map(|link| (UserId::new(as_u64(link.user_id)), link.jellyfin_user_id))
            .collect();

    let users: Vec<UserId> = links.iter().map(|(user, _)| *user).collect();
    let allowed = privacy::allowed(pool, &TRIVIA_PRIVACY, &users).await?;

    Ok(links.into_iter().filter(|(user, _)| allowed.contains(user)).collect())
}
