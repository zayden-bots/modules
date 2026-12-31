use sqlx::{PgExecutor, PgPool};
use zayden_app::config::{Area, Shown, added, edited, removed};
use zayden_app::mod_log::Editor;

const AREA: Area = Area::new("FAQ articles");
const DISCORD_EPOCH_MS: i64 = 1_420_070_400_000;
const SNOWFLAKE_TIMESTAMP_SHIFT: u32 = 22;

pub const PRIMARY_POSITION: i16 = 0;

#[derive(Debug, Clone)]
pub struct FaqArticle {
    pub id: i32,
    pub guild_id: i64,
    pub title: String,
    pub summary: String,
    pub content: String,
    pub category: Option<String>,
    pub tags: Vec<String>,
    pub source_thread_id: Option<i64>,
    pub generated: bool,
    pub updated_at: jiff_sqlx::Timestamp,
}

impl FaqArticle {
    #[must_use]
    pub fn as_new(&self) -> NewArticle<'_> {
        NewArticle {
            title: &self.title,
            summary: &self.summary,
            content: &self.content,
            category: self.category.as_deref(),
            tags: &self.tags,
        }
    }

    #[must_use]
    pub fn dated(&self) -> jiff::Timestamp {
        self.source_thread_id
            .and_then(|id| {
                jiff::Timestamp::from_millisecond(
                    (id >> SNOWFLAKE_TIMESTAMP_SHIFT) + DISCORD_EPOCH_MS,
                )
                .ok()
            })
            .unwrap_or_else(|| self.updated_at.to_jiff())
    }

    pub async fn list(
        pool: &PgPool,
        guild_id: i64,
        limit: i64,
    ) -> sqlx::Result<Vec<Self>> {
        sqlx::query_as!(
            Self,
            r#"
            SELECT id, guild_id, title, summary, content, category, tags,
                   source_thread_id, generated,
                   updated_at AS "updated_at: jiff_sqlx::Timestamp"
            FROM faq_articles
            WHERE guild_id = $1
            ORDER BY updated_at DESC
            LIMIT $2
            "#,
            guild_id,
            limit
        )
        .fetch_all(pool)
        .await
    }

    pub async fn get(
        executor: impl PgExecutor<'_>,
        guild_id: i64,
        id: i32,
    ) -> sqlx::Result<Option<Self>> {
        sqlx::query_as!(
            Self,
            r#"
            SELECT id, guild_id, title, summary, content, category, tags,
                   source_thread_id, generated,
                   updated_at AS "updated_at: jiff_sqlx::Timestamp"
            FROM faq_articles
            WHERE guild_id = $1 AND id = $2
            "#,
            guild_id,
            id
        )
        .fetch_optional(executor)
        .await
    }

    pub async fn search(
        pool: &PgPool,
        guild_id: i64,
        query: &str,
        limit: i64,
    ) -> sqlx::Result<Vec<Self>> {
        sqlx::query_as!(
            Self,
            r#"
            SELECT id, guild_id, title, summary, content, category, tags,
                   source_thread_id, generated,
                   updated_at AS "updated_at: jiff_sqlx::Timestamp"
            FROM faq_articles
            WHERE guild_id = $1
              AND search @@ websearch_to_tsquery('english', $2)
            ORDER BY ts_rank(search, websearch_to_tsquery('english', $2)) DESC,
                     updated_at DESC
            LIMIT $3
            "#,
            guild_id,
            query,
            limit
        )
        .fetch_all(pool)
        .await
    }

    pub async fn best_match_rank(
        pool: &PgPool,
        guild_id: i64,
        title: &str,
    ) -> sqlx::Result<Option<f32>> {
        sqlx::query_scalar!(
            r#"
            SELECT ts_rank(search, websearch_to_tsquery('english', $2))
                       AS "rank!"
            FROM faq_articles
            WHERE guild_id = $1
              AND search @@ websearch_to_tsquery('english', $2)
            ORDER BY 1 DESC
            LIMIT 1
            "#,
            guild_id,
            title
        )
        .fetch_optional(pool)
        .await
    }

    pub async fn similar(
        pool: &PgPool,
        guild_id: i64,
        text: &str,
        exclude: Option<i32>,
        limit: i64,
    ) -> sqlx::Result<Vec<Self>> {
        sqlx::query_as!(
            Self,
            r#"
            WITH q AS (
                SELECT replace(plainto_tsquery('english', $2)::text, ' & ', ' | ')::tsquery
                           AS query
            )
            SELECT a.id, a.guild_id, a.title, a.summary, a.content, a.category,
                   a.tags, a.source_thread_id, a.generated,
                   a.updated_at AS "updated_at: jiff_sqlx::Timestamp"
            FROM faq_articles a, q
            WHERE a.guild_id = $1
              AND a.id IS DISTINCT FROM $3
              AND a.search @@ q.query
            ORDER BY ts_rank(a.search, q.query) DESC, a.updated_at DESC
            LIMIT $4
            "#,
            guild_id,
            text,
            exclude,
            limit
        )
        .fetch_all(pool)
        .await
    }

    pub async fn insert_generated(
        pool: &PgPool,
        guild_id: i64,
        thread_id: i64,
        position: i16,
        draft: NewArticle<'_>,
    ) -> sqlx::Result<Option<Self>> {
        sqlx::query_as!(
            Self,
            r#"
            INSERT INTO faq_articles (guild_id, title, summary, content, category,
                                      tags, source_thread_id, source_position,
                                      generated)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, TRUE)
            ON CONFLICT DO NOTHING
            RETURNING id, guild_id, title, summary, content, category, tags,
                      source_thread_id, generated,
                      updated_at AS "updated_at: jiff_sqlx::Timestamp"
            "#,
            guild_id,
            draft.title,
            draft.summary,
            draft.content,
            draft.category,
            draft.tags,
            thread_id,
            position
        )
        .fetch_optional(pool)
        .await
    }

    pub async fn create(
        pool: &PgPool,
        guild_id: i64,
        article: NewArticle<'_>,
        by: Editor,
    ) -> sqlx::Result<Self> {
        let mut tx = pool.begin().await?;
        AREA.lock(&mut tx, guild_id).await?;
        let stored = sqlx::query_as!(
            Self,
            r#"
            INSERT INTO faq_articles (guild_id, title, summary, content, category,
                                      tags, generated)
            VALUES ($1, $2, $3, $4, $5, $6, FALSE)
            RETURNING id, guild_id, title, summary, content, category, tags,
                      source_thread_id, generated,
                      updated_at AS "updated_at: jiff_sqlx::Timestamp"
            "#,
            guild_id,
            article.title,
            article.summary,
            article.content,
            article.category,
            article.tags
        )
        .fetch_one(&mut *tx)
        .await?;

        let line = added(Shown::code(article.title));
        AREA.log(&mut tx, guild_id, by, &[line]).await?;
        tx.commit().await?;

        Ok(stored)
    }

    pub async fn update(
        pool: &PgPool,
        guild_id: i64,
        id: i32,
        article: NewArticle<'_>,
        by: Editor,
    ) -> sqlx::Result<Option<Self>> {
        let mut tx = pool.begin().await?;
        AREA.lock(&mut tx, guild_id).await?;
        let Some(old) = Self::get(&mut *tx, guild_id, id).await? else {
            return Ok(None);
        };
        let stored = sqlx::query_as!(
            Self,
            r#"
            UPDATE faq_articles
            SET title = $3, summary = $4, content = $5, category = $6, tags = $7,
                updated_at = now()
            WHERE guild_id = $1 AND id = $2
            RETURNING id, guild_id, title, summary, content, category, tags,
                      source_thread_id, generated,
                      updated_at AS "updated_at: jiff_sqlx::Timestamp"
            "#,
            guild_id,
            id,
            article.title,
            article.summary,
            article.content,
            article.category,
            article.tags
        )
        .fetch_optional(&mut *tx)
        .await?;

        if stored.is_some() && old.as_new() != article {
            let was = if old.title == article.title {
                String::new()
            } else {
                format!(" (was {})", Shown::code(&old.title))
            };
            let line = edited(format_args!("{}{was}", Shown::code(article.title)));
            AREA.log(&mut tx, guild_id, by, &[line]).await?;
        }
        tx.commit().await?;

        Ok(stored)
    }

    pub async fn merge(
        executor: impl PgExecutor<'_>,
        guild_id: i64,
        id: i32,
        article: NewArticle<'_>,
    ) -> sqlx::Result<Option<Self>> {
        sqlx::query_as!(
            Self,
            r#"
            UPDATE faq_articles
            SET title = $3, summary = $4, content = $5, category = $6, tags = $7,
                generated = TRUE, updated_at = now()
            WHERE guild_id = $1 AND id = $2
            RETURNING id, guild_id, title, summary, content, category, tags,
                      source_thread_id, generated,
                      updated_at AS "updated_at: jiff_sqlx::Timestamp"
            "#,
            guild_id,
            id,
            article.title,
            article.summary,
            article.content,
            article.category,
            article.tags
        )
        .fetch_optional(executor)
        .await
    }

    pub async fn delete(
        executor: impl PgExecutor<'_>,
        guild_id: i64,
        id: i32,
    ) -> sqlx::Result<bool> {
        let result = sqlx::query!(
            "DELETE FROM faq_articles WHERE guild_id = $1 AND id = $2",
            guild_id,
            id
        )
        .execute(executor)
        .await?;

        Ok(result.rows_affected() == 1)
    }

    pub async fn remove(
        pool: &PgPool,
        guild_id: i64,
        id: i32,
        by: Editor,
    ) -> sqlx::Result<bool> {
        let mut tx = pool.begin().await?;
        AREA.lock(&mut tx, guild_id).await?;
        let title = sqlx::query_scalar!(
            "DELETE FROM faq_articles WHERE guild_id = $1 AND id = $2
             RETURNING title",
            guild_id,
            id
        )
        .fetch_optional(&mut *tx)
        .await?;

        if let Some(title) = &title {
            let line = removed(Shown::code(title));
            AREA.log(&mut tx, guild_id, by, &[line]).await?;
        }
        tx.commit().await?;

        Ok(title.is_some())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewArticle<'a> {
    pub title: &'a str,
    pub summary: &'a str,
    pub content: &'a str,
    pub category: Option<&'a str>,
    pub tags: &'a [String],
}
