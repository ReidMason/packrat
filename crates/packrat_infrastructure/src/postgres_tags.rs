use std::collections::BTreeSet;

use async_trait::async_trait;
use packrat_application::{TagCommandError, TagCommandPort, TagQueryError, TagQueryPort};
use packrat_domain::asset::AssetId;
use packrat_domain::tag::{Tag, TagId, TagName};
use packrat_domain::tenant::TenantId;
use sqlx::{PgConnection, PgPool};

fn persist_error(err: sqlx::Error) -> TagCommandError {
    TagCommandError::Persist(err.to_string())
}

fn query_error(err: sqlx::Error) -> TagQueryError {
    TagQueryError::Infrastructure(err.to_string())
}

async fn find_or_create_tag(
    conn: &mut PgConnection,
    tenant_id: TenantId,
    name: &TagName,
) -> Result<Tag, sqlx::Error> {
    let tid = i64::from(tenant_id);
    let normalized = name.normalized();
    let to_tag = |id, name: String| Tag::new(TagId::from(id), tenant_id, TagName::from(name));

    let inserted = sqlx::query!(
        "INSERT INTO tags (tenant_id, name, normalized)
         VALUES ($1, $2, $3)
         ON CONFLICT (tenant_id, normalized) DO NOTHING
         RETURNING id, name",
        tid,
        name.as_str(),
        normalized,
    )
    .fetch_optional(&mut *conn)
    .await?;
    if let Some(row) = inserted {
        return Ok(to_tag(row.id, row.name));
    }

    let existing = sqlx::query!(
        "SELECT id, name FROM tags WHERE tenant_id = $1 AND normalized = $2",
        tid,
        normalized,
    )
    .fetch_one(conn)
    .await?;
    Ok(to_tag(existing.id, existing.name))
}

/// Adds tags to an asset, creating the ones that do not exist yet, and returns those named.
pub(crate) async fn add_asset_tags(
    conn: &mut PgConnection,
    tenant_id: TenantId,
    asset_id: i64,
    names: &[TagName],
) -> Result<Vec<Tag>, sqlx::Error> {
    // One fixed order, so two transactions creating the same tags can't deadlock.
    let mut names: Vec<&TagName> = names.iter().collect();
    names.sort_by_key(|name| name.normalized());
    names.dedup_by_key(|name| name.normalized());

    let mut tags = Vec::with_capacity(names.len());
    for name in names {
        tags.push(find_or_create_tag(conn, tenant_id, name).await?);
    }

    let tag_ids: Vec<i64> = tags.iter().map(|tag| i64::from(tag.id)).collect();
    insert_asset_tags(conn, asset_id, &tag_ids).await?;
    Ok(tags)
}

/// Takes tags off an asset, ignoring any it does not have.
pub(crate) async fn remove_asset_tags(
    conn: &mut PgConnection,
    tenant_id: TenantId,
    asset_id: i64,
    names: &[TagName],
) -> Result<(), sqlx::Error> {
    if names.is_empty() {
        return Ok(());
    }
    let normalized: Vec<String> = names.iter().map(TagName::normalized).collect();
    sqlx::query!(
        "DELETE FROM asset_tags USING tags
         WHERE asset_tags.asset_id = $1
           AND tags.id = asset_tags.tag_id
           AND tags.tenant_id = $2
           AND tags.normalized = ANY($3)",
        asset_id,
        i64::from(tenant_id),
        &normalized,
    )
    .execute(conn)
    .await?;
    Ok(())
}

async fn insert_asset_tags(
    conn: &mut PgConnection,
    asset_id: i64,
    tag_ids: &[i64],
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO asset_tags (asset_id, tag_id)
         SELECT $1, tag_id FROM unnest($2::bigint[]) AS tag_id ORDER BY tag_id
         ON CONFLICT DO NOTHING",
        asset_id,
        tag_ids,
    )
    .execute(conn)
    .await?;
    Ok(())
}

pub struct PostgresTags {
    pool: PgPool,
}

impl PostgresTags {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl TagQueryPort for PostgresTags {
    async fn list_tags(
        &self,
        tenant_id: TenantId,
        prefix: Option<&str>,
    ) -> Result<Vec<Tag>, TagQueryError> {
        let tid = i64::from(tenant_id);
        let normalized_prefix: Option<String> = prefix
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_lowercase());

        let rows = sqlx::query!(
            r#"SELECT id, tenant_id, name FROM tags
               WHERE tenant_id = $1
                 AND ($2::text IS NULL OR normalized LIKE $2 || '%')
               ORDER BY lower(name) ASC"#,
            tid,
            normalized_prefix as Option<String>,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(query_error)?;

        Ok(rows
            .into_iter()
            .map(|row| {
                Tag::new(
                    TagId::from(row.id),
                    TenantId::from(row.tenant_id),
                    TagName::from(row.name),
                )
            })
            .collect())
    }
}

#[async_trait]
impl TagCommandPort for PostgresTags {
    async fn ensure_tag(&self, tenant_id: TenantId, name: TagName) -> Result<Tag, TagCommandError> {
        let mut conn = self.pool.acquire().await.map_err(persist_error)?;
        find_or_create_tag(&mut conn, tenant_id, &name)
            .await
            .map_err(persist_error)
    }

    async fn set_asset_tags(
        &self,
        tenant_id: TenantId,
        asset_id: AssetId,
        tag_ids: Vec<TagId>,
    ) -> Result<(), TagCommandError> {
        let tid = i64::from(tenant_id);
        let aid = i64::from(asset_id);

        let mut tx = self.pool.begin().await.map_err(persist_error)?;

        // Every change to an asset's tags locks the asset first, so they can't mix or deadlock.
        let asset_row = sqlx::query!(
            "SELECT tenant_id FROM assets WHERE id = $1 AND deleted IS NULL FOR NO KEY UPDATE",
            aid,
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(persist_error)?;

        match asset_row {
            Some(row) if row.tenant_id == tid => {}
            Some(_) => return Err(TagCommandError::AssetInAnotherTenant),
            None => return Err(TagCommandError::AssetNotFound),
        }

        let unique: BTreeSet<i64> = tag_ids.into_iter().map(i64::from).collect();
        let unique = Vec::from_iter(unique);

        if unique.is_empty() {
            sqlx::query!("DELETE FROM asset_tags WHERE asset_id = $1", aid)
                .execute(&mut *tx)
                .await
                .map_err(persist_error)?;
            tx.commit().await.map_err(persist_error)?;
            return Ok(());
        }

        let count: i64 = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*)::bigint FROM tags WHERE tenant_id = $1 AND id = ANY($2)",
        )
        .bind(tid)
        .bind(&unique)
        .fetch_one(&mut *tx)
        .await
        .map_err(persist_error)?;

        if count != unique.len() as i64 {
            return Err(TagCommandError::TagNotFound);
        }

        sqlx::query!("DELETE FROM asset_tags WHERE asset_id = $1", aid)
            .execute(&mut *tx)
            .await
            .map_err(persist_error)?;

        insert_asset_tags(&mut tx, aid, &unique)
            .await
            .map_err(persist_error)?;

        tx.commit().await.map_err(persist_error)?;
        Ok(())
    }
}
