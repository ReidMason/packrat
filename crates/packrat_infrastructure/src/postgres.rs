use std::collections::HashMap;

use async_trait::async_trait;
use jiff_sqlx::Timestamp;
use packrat_application::{
    AssetCommandError, AssetCommandPort, AssetQueryError, AssetQueryPort, AssetSearchQuery,
    AssetWithTags, InboxCommandError,
};
use packrat_domain::aggregates::partial_asset::{ExpectedAsset, PartialAsset};
use packrat_domain::asset::{
    Asset, AssetDescription, AssetId, AssetName, AssetTimestamp, NewAsset,
};
use packrat_domain::photo::{Photo, PhotoId};
use packrat_domain::tag::{Tag, TagId, TagName};
use packrat_domain::tenant::TenantId;
use sqlx::postgres::PgPoolOptions;
use sqlx::{PgConnection, PgPool};

use crate::postgres_inbox::{delete_unused_photo, insert_photo};
use crate::postgres_tags::{add_asset_tags, remove_asset_tags};
use crate::timestamp::{from_db, to_db};

struct AssetRow {
    id: i64,
    tenant_id: i64,
    name: String,
    description: Option<String>,
    parent_id: Option<i64>,
    is_container: bool,
    photo_id: Option<i64>,
    created: Timestamp,
    deleted: Option<Timestamp>,
}

impl From<AssetRow> for Asset {
    fn from(row: AssetRow) -> Self {
        Self {
            id: AssetId::from(row.id),
            tenant_id: TenantId::from(row.tenant_id),
            name: AssetName::from(row.name),
            description: row.description.map(AssetDescription::from),
            parent: row.parent_id.map(AssetId::from),
            is_container: row.is_container,
            photo: row.photo_id.map(PhotoId::from),
            created: from_db(row.created),
            deleted: row.deleted.map(from_db),
        }
    }
}

fn tag_from_db(id: i64, tenant_id: i64, name: String) -> Tag {
    Tag::new(
        TagId::from(id),
        TenantId::from(tenant_id),
        TagName::from(name),
    )
}

fn persist_error(err: sqlx::Error) -> AssetCommandError {
    AssetCommandError::Persist(err.to_string())
}

fn photo_error(err: InboxCommandError) -> AssetCommandError {
    AssetCommandError::Persist(err.to_string())
}

fn query_error(err: sqlx::Error) -> AssetQueryError {
    AssetQueryError::Infrastructure(err.to_string())
}

/// Checks that `parent` can hold assets, and keeps it that way until the transaction ends.
pub(crate) async fn lock_parent(
    conn: &mut PgConnection,
    tenant_id: i64,
    parent: i64,
) -> Result<(), AssetCommandError> {
    let parent = sqlx::query!(
        "SELECT tenant_id, is_container FROM assets WHERE id = $1 AND deleted IS NULL FOR SHARE",
        parent,
    )
    .fetch_optional(conn)
    .await
    .map_err(persist_error)?
    .ok_or(AssetCommandError::ParentNotFound)?;
    if parent.tenant_id != tenant_id {
        return Err(AssetCommandError::ParentInAnotherTenant);
    }
    if !parent.is_container {
        return Err(AssetCommandError::ParentNotAContainer);
    }
    Ok(())
}

/// Says whether `container` holds any assets, and keeps others out until the transaction ends.
async fn lock_and_check_holds_assets(
    conn: &mut PgConnection,
    tenant_id: i64,
    container: i64,
) -> Result<bool, AssetCommandError> {
    // Locked in its own statement, so the check below sees assets added while waiting.
    sqlx::query!(
        "SELECT id FROM assets
         WHERE id = $1 AND tenant_id = $2 AND deleted IS NULL
         FOR NO KEY UPDATE",
        container,
        tenant_id,
    )
    .fetch_optional(&mut *conn)
    .await
    .map_err(persist_error)?
    .ok_or(AssetCommandError::NotFound)?;

    sqlx::query_scalar!(
        r#"SELECT EXISTS (
               SELECT 1 FROM assets WHERE parent_id = $1 AND deleted IS NULL
           ) AS "exists!""#,
        container,
    )
    .fetch_one(conn)
    .await
    .map_err(persist_error)
}

/// Creates the asset and any missing tags, locking its location first.
pub(crate) async fn insert_asset(
    conn: &mut PgConnection,
    tenant_id: TenantId,
    new_asset: NewAsset,
    photo: Option<PhotoId>,
) -> Result<AssetWithTags, AssetCommandError> {
    let tid = i64::from(tenant_id);
    if let Some(parent) = new_asset.parent {
        lock_parent(&mut *conn, tid, i64::from(parent)).await?;
    }

    let created = AssetTimestamp::now();
    let id: i64 = sqlx::query_scalar!(
        r#"INSERT INTO assets
               (name, description, parent_id, is_container, photo_id, created, tenant_id)
           VALUES ($1, $2, $3, $4, $5, $6, $7)
           RETURNING id"#,
        new_asset.name.as_str(),
        new_asset.description.as_ref().map(AssetDescription::as_str),
        new_asset.parent.map(i64::from),
        new_asset.is_container,
        photo.map(i64::from),
        to_db(created) as _,
        tid,
    )
    .fetch_one(&mut *conn)
    .await
    .map_err(persist_error)?;
    let tags = add_asset_tags(conn, tenant_id, id, &new_asset.tags)
        .await
        .map_err(persist_error)?;

    let asset = new_asset.into_asset(AssetId::from(id), tenant_id, photo, created);
    Ok(AssetWithTags::new(asset, tags))
}

pub struct PostgresAssetCommand {
    pool: PgPool,
}

impl PostgresAssetCommand {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl AssetCommandPort for PostgresAssetCommand {
    async fn create_asset(
        &self,
        tenant_id: TenantId,
        new_asset: NewAsset,
    ) -> Result<AssetWithTags, AssetCommandError> {
        let mut tx = self.pool.begin().await.map_err(persist_error)?;
        let created = insert_asset(&mut tx, tenant_id, new_asset, None).await?;
        tx.commit().await.map_err(persist_error)?;
        Ok(created)
    }

    async fn update_asset(
        &self,
        tenant_id: TenantId,
        id: AssetId,
        changes: PartialAsset,
    ) -> Result<(), AssetCommandError> {
        let tid = i64::from(tenant_id);
        let id = i64::from(id);
        let mut tx = self.pool.begin().await.map_err(persist_error)?;

        if let Some(Some(parent)) = changes.parent {
            let parent = i64::from(parent);
            // Serialises moves, so two at once can't form a cycle.
            sqlx::query!(
                "SELECT id FROM tenants WHERE id = $1 FOR NO KEY UPDATE",
                tid
            )
            .fetch_optional(&mut *tx)
            .await
            .map_err(persist_error)?;

            lock_parent(&mut tx, tid, parent).await?;

            let parent_inside_asset = sqlx::query_scalar!(
                r#"WITH RECURSIVE ancestors AS (
                       SELECT id, parent_id FROM assets WHERE id = $1
                       UNION
                       SELECT a.id, a.parent_id FROM assets a
                       INNER JOIN ancestors c ON a.id = c.parent_id
                   )
                   SELECT EXISTS (SELECT 1 FROM ancestors WHERE id = $2) AS "exists!""#,
                parent,
                id,
            )
            .fetch_one(&mut *tx)
            .await
            .map_err(persist_error)?;
            if parent_inside_asset {
                return Err(AssetCommandError::ParentInsideAsset);
            }
        }

        if changes.is_container == Some(false)
            && lock_and_check_holds_assets(&mut tx, tid, id).await?
        {
            return Err(AssetCommandError::ContainerNotEmpty);
        }

        if changes.expected != ExpectedAsset::default() {
            let current = sqlx::query!(
                "SELECT description, parent_id FROM assets
                 WHERE id = $1 AND tenant_id = $2 AND deleted IS NULL
                 FOR NO KEY UPDATE",
                id,
                tid,
            )
            .fetch_optional(&mut *tx)
            .await
            .map_err(persist_error)?
            .ok_or(AssetCommandError::NotFound)?;
            let description = current.description.map(AssetDescription::from);
            let parent = current.parent_id.map(AssetId::from);
            if !changes.expected.matches(&description, parent) {
                return Err(AssetCommandError::ChangedMeanwhile);
            }
        }

        let result = sqlx::query!(
            r#"UPDATE assets
               SET name = COALESCE($1, name),
                   description = CASE WHEN $2 THEN $3 ELSE description END,
                   parent_id = CASE WHEN $4 THEN $5 ELSE parent_id END,
                   is_container = COALESCE($6, is_container)
               WHERE id = $7 AND tenant_id = $8 AND deleted IS NULL"#,
            changes.name.map(String::from),
            changes.description.is_some(),
            changes.description.flatten().map(String::from),
            changes.parent.is_some(),
            changes.parent.flatten().map(i64::from),
            changes.is_container,
            id,
            tid,
        )
        .execute(&mut *tx)
        .await
        .map_err(persist_error)?;

        if result.rows_affected() == 0 {
            return Err(AssetCommandError::NotFound);
        }
        remove_asset_tags(&mut tx, tenant_id, id, &changes.remove_tags)
            .await
            .map_err(persist_error)?;
        add_asset_tags(&mut tx, tenant_id, id, &changes.add_tags)
            .await
            .map_err(persist_error)?;

        tx.commit().await.map_err(persist_error)
    }

    async fn set_asset_photo(
        &self,
        tenant_id: TenantId,
        id: AssetId,
        photo: Option<Photo>,
    ) -> Result<(), AssetCommandError> {
        let id = i64::from(id);
        let mut tx = self.pool.begin().await.map_err(persist_error)?;
        let old = sqlx::query_scalar!(
            "SELECT photo_id FROM assets
             WHERE id = $1 AND tenant_id = $2 AND deleted IS NULL
             FOR NO KEY UPDATE",
            id,
            i64::from(tenant_id),
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(persist_error)?
        .ok_or(AssetCommandError::NotFound)?;

        let new = match &photo {
            Some(photo) => Some(
                insert_photo(&mut tx, tenant_id, photo)
                    .await
                    .map_err(photo_error)?,
            ),
            None => None,
        };
        sqlx::query!(
            "UPDATE assets SET photo_id = $1 WHERE id = $2",
            new.map(i64::from),
            id,
        )
        .execute(&mut *tx)
        .await
        .map_err(persist_error)?;

        if let Some(old) = old {
            sqlx::query!("SELECT id FROM photos WHERE id = $1 FOR UPDATE", old)
                .fetch_optional(&mut *tx)
                .await
                .map_err(persist_error)?;
            delete_unused_photo(&mut tx, PhotoId::from(old))
                .await
                .map_err(photo_error)?;
        }
        tx.commit().await.map_err(persist_error)
    }

    async fn delete_asset(
        &self,
        tenant_id: TenantId,
        id: AssetId,
    ) -> Result<(), AssetCommandError> {
        let tid = i64::from(tenant_id);
        let id = i64::from(id);
        let mut tx = self.pool.begin().await.map_err(persist_error)?;
        if lock_and_check_holds_assets(&mut tx, tid, id).await? {
            return Err(AssetCommandError::HasChildren);
        }
        sqlx::query!("UPDATE assets SET deleted = NOW() WHERE id = $1", id)
            .execute(&mut *tx)
            .await
            .map_err(persist_error)?;
        tx.commit().await.map_err(persist_error)
    }
}

pub struct PostgresAssetQuery {
    pool: PgPool,
}

impl PostgresAssetQuery {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    async fn load_tags_for_assets(
        &self,
        tenant_id: TenantId,
        asset_ids: &[i64],
    ) -> Result<HashMap<i64, Vec<Tag>>, AssetQueryError> {
        if asset_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let tid = i64::from(tenant_id);
        let rows = sqlx::query!(
            r#"SELECT at.asset_id, t.id as "tag_id!", t.tenant_id, t.name
               FROM asset_tags at
               INNER JOIN tags t ON t.id = at.tag_id
               WHERE at.asset_id = ANY($1) AND t.tenant_id = $2
               ORDER BY at.asset_id ASC, lower(t.name) ASC"#,
            asset_ids as &[i64],
            tid,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(query_error)?;

        let mut map: HashMap<i64, Vec<Tag>> = HashMap::new();
        for row in rows {
            map.entry(row.asset_id).or_default().push(tag_from_db(
                row.tag_id,
                row.tenant_id,
                row.name,
            ));
        }
        Ok(map)
    }

    async fn merge_with_tags(
        &self,
        tenant_id: TenantId,
        rows: Vec<AssetRow>,
    ) -> Result<Vec<AssetWithTags>, AssetQueryError> {
        let ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
        let mut map = self.load_tags_for_assets(tenant_id, &ids).await?;
        Ok(rows
            .into_iter()
            .map(|row| {
                let tags = map.remove(&row.id).unwrap_or_default();
                AssetWithTags::new(row.into(), tags)
            })
            .collect())
    }
}

#[async_trait]
impl AssetQueryPort for PostgresAssetQuery {
    async fn get_asset_by_id(
        &self,
        tenant_id: TenantId,
        id: AssetId,
    ) -> Result<Option<AssetWithTags>, AssetQueryError> {
        let Some(row) = sqlx::query_as!(
            AssetRow,
            r#"SELECT id, tenant_id, name, description, parent_id, is_container, photo_id, created AS "created: Timestamp", deleted AS "deleted: Timestamp" FROM assets WHERE id = $1 AND tenant_id = $2"#,
            i64::from(id),
            i64::from(tenant_id),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(query_error)?
        else {
            return Ok(None);
        };

        let id = row.id;
        let mut map = self.load_tags_for_assets(tenant_id, &[id]).await?;
        let tags = map.remove(&id).unwrap_or_default();
        Ok(Some(AssetWithTags::new(row.into(), tags)))
    }

    async fn list_active_assets(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<AssetWithTags>, AssetQueryError> {
        let rows = sqlx::query_as!(
            AssetRow,
            r#"SELECT id, tenant_id, name, description, parent_id, is_container, photo_id, created AS "created: Timestamp", deleted AS "deleted: Timestamp" FROM assets WHERE deleted IS NULL AND tenant_id = $1 ORDER BY (parent_id IS NULL) DESC, LOWER(name) ASC"#,
            i64::from(tenant_id),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(query_error)?;

        self.merge_with_tags(tenant_id, rows).await
    }

    async fn search_assets(
        &self,
        tenant_id: TenantId,
        query: &AssetSearchQuery,
    ) -> Result<Vec<AssetWithTags>, AssetQueryError> {
        let name = query
            .name
            .as_ref()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        let fuzzy = query
            .fuzzyname
            .as_ref()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());

        let rows = sqlx::query_as!(
            AssetRow,
            r#"SELECT id, tenant_id, name, description, parent_id, is_container, photo_id, created AS "created: Timestamp", deleted AS "deleted: Timestamp" FROM assets
               WHERE deleted IS NULL AND tenant_id = $1
                 AND ($2::text IS NULL OR name = $2)
                 AND ($3::text IS NULL OR strpos(lower(name), lower($3)) > 0)
                 AND ($4::text IS NULL
                      OR strpos(lower(name), lower($4)) > 0
                      OR strpos(lower(description), lower($4)) > 0)
               ORDER BY (parent_id IS NULL) DESC, LOWER(name) ASC"#,
            i64::from(tenant_id),
            name as Option<String>,
            fuzzy as Option<String>,
            query.text.as_deref(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(query_error)?;

        self.merge_with_tags(tenant_id, rows).await
    }

    async fn list_child_assets(
        &self,
        tenant_id: TenantId,
        parent_id: AssetId,
    ) -> Result<Vec<AssetWithTags>, AssetQueryError> {
        let rows = sqlx::query_as!(
            AssetRow,
            r#"SELECT id, tenant_id, name, description, parent_id, is_container, photo_id, created AS "created: Timestamp", deleted AS "deleted: Timestamp" FROM assets WHERE deleted IS NULL AND tenant_id = $1 AND parent_id = $2 ORDER BY LOWER(name) ASC"#,
            i64::from(tenant_id),
            i64::from(parent_id),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(query_error)?;

        self.merge_with_tags(tenant_id, rows).await
    }
}

pub async fn connect_pool(database_url: &str) -> Result<PgPool, sqlx::Error> {
    PgPoolOptions::new()
        .max_connections(5)
        .connect(database_url)
        .await
}

pub async fn run_migrations(pool: &PgPool) -> Result<(), sqlx::migrate::MigrateError> {
    sqlx::migrate!("./migrations").run(pool).await
}

pub async fn ping_database(pool: &PgPool) -> Result<(), sqlx::Error> {
    sqlx::query_scalar!(r#"SELECT 1 as "one!: i32""#)
        .fetch_one(pool)
        .await?;
    Ok(())
}

#[cfg(test)]
mod postgres_tests {
    use super::*;
    use crate::postgres_tags::PostgresTags;
    use packrat_application::{AssetQueryPort, TagCommandError, TagCommandPort, TagQueryPort};
    use packrat_domain::tag::TagName;
    use packrat_domain::tenant::TenantId;

    async fn insert_test_tenant(pool: &PgPool) -> TenantId {
        let id: i64 = sqlx::query_scalar!(
            "INSERT INTO tenants (name) VALUES ($1) RETURNING id",
            "postgres asset tests",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        TenantId::from(id)
    }

    #[sqlx::test]
    async fn test_delete_asset_errors_when_is_parent(pool: PgPool) {
        let tenant_id = insert_test_tenant(&pool).await;
        let command = PostgresAssetCommand::new(pool.clone());

        let parent = create_container(&command, tenant_id, "Parent", None).await;

        let _child = create(&command, tenant_id, "Child", Some(parent)).await;

        let result = command.delete_asset(tenant_id, parent).await;

        assert!(result.is_err());
        assert_eq!(result.unwrap_err(), AssetCommandError::HasChildren);

        let row = sqlx::query!(
            r#"SELECT deleted AS "deleted: Timestamp" FROM assets WHERE id = $1"#,
            i64::from(parent),
        )
        .fetch_one(&pool)
        .await
        .unwrap();

        assert!(row.deleted.is_none());
    }

    #[sqlx::test]
    async fn test_delete_non_existent_asset_returns_error(pool: PgPool) {
        let tenant_id = insert_test_tenant(&pool).await;
        let command = PostgresAssetCommand::new(pool);
        let fake_id = AssetId::from(999);

        let result = command.delete_asset(tenant_id, fake_id).await;

        assert!(result.is_err());
        assert_eq!(result.unwrap_err(), AssetCommandError::NotFound);
    }

    #[sqlx::test]
    async fn test_delete_asset_successfully(pool: PgPool) {
        let tenant_id = insert_test_tenant(&pool).await;
        let command = PostgresAssetCommand::new(pool.clone());
        let asset = create(&command, tenant_id, "Target", None).await;

        let result = command.delete_asset(tenant_id, asset).await;

        assert!(result.is_ok());

        let row = sqlx::query!(
            r#"SELECT deleted AS "deleted: Timestamp" FROM assets WHERE id = $1"#,
            i64::from(asset),
        )
        .fetch_one(&pool)
        .await
        .unwrap();

        assert!(row.deleted.is_some());
    }

    #[sqlx::test]
    async fn asset_timestamps_survive_a_round_trip(pool: PgPool) {
        let tenant_id = insert_test_tenant(&pool).await;
        let command = PostgresAssetCommand::new(pool.clone());
        let query = PostgresAssetQuery::new(pool);
        let created = command
            .create_asset(tenant_id, new_asset("Camera", None))
            .await
            .unwrap()
            .asset;
        command.delete_asset(tenant_id, created.id).await.unwrap();

        let stored = query
            .get_asset_by_id(tenant_id, created.id)
            .await
            .unwrap()
            .unwrap()
            .asset;

        let micros = |t: AssetTimestamp| jiff::Timestamp::from(t).as_microsecond();
        assert!((micros(stored.created) - micros(created.created)).abs() <= 1);
        assert!(stored.deleted.unwrap() >= stored.created);
    }

    #[sqlx::test]
    async fn test_update_asset_name_only(pool: PgPool) {
        let tenant_id = insert_test_tenant(&pool).await;
        let command = PostgresAssetCommand::new(pool.clone());
        let asset = create(&command, tenant_id, "Old Name", None).await;

        let changes = PartialAsset {
            name: Some(AssetName::from("New Name")),
            ..Default::default()
        };

        let result = command.update_asset(tenant_id, asset, changes).await;
        assert!(result.is_ok());

        let row = sqlx::query!("SELECT name FROM assets WHERE id = $1", i64::from(asset),)
            .fetch_one(&pool)
            .await
            .unwrap();

        assert_eq!(row.name, "New Name");
    }

    fn new_asset(name: &str, parent: Option<AssetId>) -> NewAsset {
        NewAsset {
            name: AssetName::from(name),
            description: None,
            parent,
            is_container: false,
            tags: vec![],
        }
    }

    async fn create(
        command: &PostgresAssetCommand,
        tenant_id: TenantId,
        name: &str,
        parent: Option<AssetId>,
    ) -> AssetId {
        command
            .create_asset(tenant_id, new_asset(name, parent))
            .await
            .unwrap()
            .asset
            .id
    }

    async fn create_container(
        command: &PostgresAssetCommand,
        tenant_id: TenantId,
        name: &str,
        parent: Option<AssetId>,
    ) -> AssetId {
        let container = NewAsset {
            is_container: true,
            ..new_asset(name, parent)
        };
        command
            .create_asset(tenant_id, container)
            .await
            .unwrap()
            .asset
            .id
    }

    fn mark_container(is_container: bool) -> PartialAsset {
        PartialAsset {
            is_container: Some(is_container),
            ..Default::default()
        }
    }

    fn move_to(parent: Option<AssetId>) -> PartialAsset {
        PartialAsset {
            parent: Some(parent),
            ..Default::default()
        }
    }

    #[sqlx::test]
    async fn moving_an_asset_changes_only_its_parent(pool: PgPool) {
        let tenant_id = insert_test_tenant(&pool).await;
        let command = PostgresAssetCommand::new(pool.clone());
        let query = PostgresAssetQuery::new(pool);
        let garage = create_container(&command, tenant_id, "Garage", None).await;
        let toolbox = create(&command, tenant_id, "Toolbox", None).await;

        for parent in [Some(garage), None] {
            command
                .update_asset(tenant_id, toolbox, move_to(parent))
                .await
                .unwrap();
            let asset = query
                .get_asset_by_id(tenant_id, toolbox)
                .await
                .unwrap()
                .unwrap()
                .asset;
            assert_eq!(asset.parent, parent);
            assert_eq!(asset.name.as_str(), "Toolbox");
        }
    }

    #[sqlx::test]
    async fn a_description_is_stored_changed_and_cleared_alone(pool: PgPool) {
        let tenant_id = insert_test_tenant(&pool).await;
        let command = PostgresAssetCommand::new(pool.clone());
        let query = PostgresAssetQuery::new(pool);
        let garage = create_container(&command, tenant_id, "Garage", None).await;
        let drill = command
            .create_asset(
                tenant_id,
                NewAsset {
                    description: AssetDescription::parse("Corded"),
                    ..new_asset("Drill", Some(garage))
                },
            )
            .await
            .unwrap()
            .asset
            .id;
        let rename = PartialAsset {
            name: Some(AssetName::from("Hammer drill")),
            ..Default::default()
        };
        let describe = |text| PartialAsset {
            description: Some(AssetDescription::parse(text)),
            ..Default::default()
        };

        for (changes, expected) in [
            (PartialAsset::default(), ("Drill", Some("Corded"))),
            (rename, ("Hammer drill", Some("Corded"))),
            (describe("Cordless"), ("Hammer drill", Some("Cordless"))),
            (describe(""), ("Hammer drill", None)),
        ] {
            command
                .update_asset(tenant_id, drill, changes)
                .await
                .unwrap();
            let asset = query
                .get_asset_by_id(tenant_id, drill)
                .await
                .unwrap()
                .unwrap()
                .asset;
            let description = asset.description.as_ref().map(AssetDescription::as_str);
            assert_eq!((asset.name.as_str(), description), expected);
            assert_eq!(asset.parent, Some(garage));
        }
    }

    #[sqlx::test]
    async fn text_search_covers_names_and_descriptions(pool: PgPool) {
        let tenant_id = insert_test_tenant(&pool).await;
        let other_tenant = insert_test_tenant(&pool).await;
        let command = PostgresAssetCommand::new(pool.clone());
        let query = PostgresAssetQuery::new(pool);
        for (tenant, name, description) in [
            (tenant_id, "Drill", "Cordless, 100% charged"),
            (tenant_id, "Cordless kettle", ""),
            (tenant_id, "Spanner", "10mm"),
            (other_tenant, "Foreign", "Cordless"),
        ] {
            let asset = NewAsset {
                description: AssetDescription::parse(description),
                ..new_asset(name, None)
            };
            command.create_asset(tenant, asset).await.unwrap();
        }

        for (text, expected) in [
            ("cordLESS", vec!["Cordless kettle", "Drill"]),
            ("0%", vec!["Drill"]),
            ("spanner", vec!["Spanner"]),
            ("saw", vec![]),
        ] {
            let search = AssetSearchQuery {
                text: Some(text.into()),
                ..Default::default()
            };
            let found = query.search_assets(tenant_id, &search).await.unwrap();
            let names: Vec<_> = found.iter().map(|a| a.asset.name.as_str()).collect();
            assert_eq!(names, expected, "{text}");
        }
    }

    #[sqlx::test]
    async fn deleted_assets_are_neither_listed_nor_found_by_search(pool: PgPool) {
        let tenant_id = insert_test_tenant(&pool).await;
        let command = PostgresAssetCommand::new(pool.clone());
        let query = PostgresAssetQuery::new(pool);
        let old = create(&command, tenant_id, "Old drill", None).await;
        let new = create(&command, tenant_id, "New drill", None).await;
        command.delete_asset(tenant_id, old).await.unwrap();

        let search = AssetSearchQuery {
            text: Some("drill".into()),
            ..Default::default()
        };
        for found in [
            query.list_active_assets(tenant_id).await.unwrap(),
            query.search_assets(tenant_id, &search).await.unwrap(),
        ] {
            let ids: Vec<_> = found.iter().map(|a| a.asset.id).collect();
            assert_eq!(ids, [new]);
        }
    }

    #[sqlx::test]
    async fn moving_rejects_descendants_and_unusable_parents(pool: PgPool) {
        let tenant_id = insert_test_tenant(&pool).await;
        let other_tenant = insert_test_tenant(&pool).await;
        let command = PostgresAssetCommand::new(pool);
        let garage = create_container(&command, tenant_id, "Garage", None).await;
        let toolbox = create_container(&command, tenant_id, "Toolbox", Some(garage)).await;
        let spanner = create_container(&command, tenant_id, "Spanner", Some(toolbox)).await;
        let foreign = create(&command, other_tenant, "Foreign", None).await;

        for (parent, expected) in [
            (garage, AssetCommandError::ParentInsideAsset),
            (toolbox, AssetCommandError::ParentInsideAsset),
            (spanner, AssetCommandError::ParentInsideAsset),
            (foreign, AssetCommandError::ParentInAnotherTenant),
            (AssetId::from(999), AssetCommandError::ParentNotFound),
        ] {
            let result = command
                .update_asset(tenant_id, garage, move_to(Some(parent)))
                .await;
            assert_eq!(result, Err(expected));
        }
    }

    #[sqlx::test]
    async fn opposing_moves_wait_for_each_other(pool: PgPool) {
        let tenant_id = insert_test_tenant(&pool).await;
        let command = PostgresAssetCommand::new(pool.clone());
        let a = create_container(&command, tenant_id, "A", None).await;
        let b = create_container(&command, tenant_id, "B", None).await;

        for _ in 0..20 {
            let (first, second) = tokio::join!(
                command.update_asset(tenant_id, a, move_to(Some(b))),
                command.update_asset(tenant_id, b, move_to(Some(a))),
            );
            assert!(first.is_ok() != second.is_ok());
            for id in [a, b] {
                command
                    .update_asset(tenant_id, id, move_to(None))
                    .await
                    .unwrap();
            }
        }
    }

    #[sqlx::test]
    async fn only_containers_can_hold_assets(pool: PgPool) {
        let tenant_id = insert_test_tenant(&pool).await;
        let command = PostgresAssetCommand::new(pool);
        let spanner = create(&command, tenant_id, "Spanner", None).await;
        let drill = create(&command, tenant_id, "Drill", None).await;

        let created = command
            .create_asset(tenant_id, new_asset("Bolt", Some(spanner)))
            .await;
        let moved = command
            .update_asset(tenant_id, drill, move_to(Some(spanner)))
            .await;

        assert_eq!(created, Err(AssetCommandError::ParentNotAContainer));
        assert_eq!(moved, Err(AssetCommandError::ParentNotAContainer));
    }

    #[sqlx::test]
    async fn the_container_setting_is_stored_and_changed_alone(pool: PgPool) {
        let tenant_id = insert_test_tenant(&pool).await;
        let command = PostgresAssetCommand::new(pool.clone());
        let query = PostgresAssetQuery::new(pool);
        let toolbox = create_container(&command, tenant_id, "Toolbox", None).await;

        for (changes, expected) in [
            (PartialAsset::default(), true),
            (mark_container(false), false),
            (mark_container(true), true),
        ] {
            command
                .update_asset(tenant_id, toolbox, changes)
                .await
                .unwrap();
            let listed = query.list_active_assets(tenant_id).await.unwrap();
            assert_eq!(listed[0].asset.is_container, expected);
            assert_eq!(listed[0].asset.name.as_str(), "Toolbox");
        }
    }

    #[sqlx::test]
    async fn a_container_can_be_unmarked_only_once_it_is_empty(pool: PgPool) {
        let tenant_id = insert_test_tenant(&pool).await;
        let other_tenant = insert_test_tenant(&pool).await;
        let command = PostgresAssetCommand::new(pool);
        let toolbox = create_container(&command, tenant_id, "Toolbox", None).await;
        let spanner = create(&command, tenant_id, "Spanner", Some(toolbox)).await;
        let unmark = |tenant| command.update_asset(tenant, toolbox, mark_container(false));

        assert_eq!(
            unmark(tenant_id).await,
            Err(AssetCommandError::ContainerNotEmpty)
        );
        assert_eq!(unmark(other_tenant).await, Err(AssetCommandError::NotFound));
        command.delete_asset(tenant_id, spanner).await.unwrap();
        assert_eq!(unmark(tenant_id).await, Ok(()));
    }

    #[sqlx::test]
    async fn unmarking_a_container_races_safely_with_filling_it(pool: PgPool) {
        let tenant_id = insert_test_tenant(&pool).await;
        let command = PostgresAssetCommand::new(pool);
        let drill = create(&command, tenant_id, "Drill", None).await;

        for _ in 0..20 {
            let toolbox = create_container(&command, tenant_id, "Toolbox", None).await;
            let (unmarked, created) = tokio::join!(
                command.update_asset(tenant_id, toolbox, mark_container(false)),
                command.create_asset(tenant_id, new_asset("Spanner", Some(toolbox))),
            );
            assert!(unmarked.is_ok() != created.is_ok());

            let shelf = create_container(&command, tenant_id, "Shelf", None).await;
            let (moved, unmarked) = tokio::join!(
                command.update_asset(tenant_id, drill, move_to(Some(shelf))),
                command.update_asset(tenant_id, shelf, mark_container(false)),
            );
            assert!(unmarked.is_ok() != moved.is_ok());
        }
    }

    #[sqlx::test]
    async fn deleting_a_container_races_safely_with_filling_it(pool: PgPool) {
        let tenant_id = insert_test_tenant(&pool).await;
        let command = PostgresAssetCommand::new(pool);
        let drill = create(&command, tenant_id, "Drill", None).await;

        for _ in 0..20 {
            let toolbox = create_container(&command, tenant_id, "Toolbox", None).await;
            let (deleted, created) = tokio::join!(
                command.delete_asset(tenant_id, toolbox),
                command.create_asset(tenant_id, new_asset("Spanner", Some(toolbox))),
            );
            assert!(deleted.is_ok() != created.is_ok());

            let shelf = create_container(&command, tenant_id, "Shelf", None).await;
            let (moved, deleted) = tokio::join!(
                command.update_asset(tenant_id, drill, move_to(Some(shelf))),
                command.delete_asset(tenant_id, shelf),
            );
            assert!(deleted.is_ok() != moved.is_ok());
        }
    }

    #[sqlx::test(migrations = false)]
    async fn the_migration_marks_assets_that_hold_active_assets(pool: PgPool) {
        const CONTAINER_MIGRATION: i64 = 20261228109000;
        let mut before = sqlx::migrate!("./migrations");
        before
            .migrations
            .to_mut()
            .retain(|m| m.version < CONTAINER_MIGRATION);
        before.run(&pool).await.unwrap();
        let tenant_id = insert_test_tenant(&pool).await;
        sqlx::query(
            "INSERT INTO assets (id, tenant_id, name, parent_id, deleted) VALUES
                (1, $1, 'Garage', NULL, NULL),
                (2, $1, 'Toolbox', 1, NULL),
                (3, $1, 'Spanner', 2, NULL),
                (4, $1, 'Emptied box', NULL, NULL),
                (5, $1, 'Lost bolt', 4, NOW())",
        )
        .bind(i64::from(tenant_id))
        .execute(&pool)
        .await
        .unwrap();

        run_migrations(&pool).await.unwrap();

        let assets = PostgresAssetQuery::new(pool)
            .list_active_assets(tenant_id)
            .await
            .unwrap();
        let mut containers: Vec<_> = assets
            .iter()
            .filter(|a| a.asset.is_container)
            .map(|a| a.asset.name.as_str())
            .collect();
        containers.sort_unstable();
        assert_eq!(assets.len(), 4);
        assert_eq!(containers, ["Garage", "Toolbox"]);
    }

    fn tagged(name: &str, tags: &[&str]) -> NewAsset {
        NewAsset {
            tags: tags.iter().copied().map(TagName::from).collect(),
            ..new_asset(name, None)
        }
    }

    fn tag_names(tags: &[Tag]) -> Vec<&str> {
        tags.iter().map(|tag| tag.name.as_str()).collect()
    }

    #[sqlx::test]
    async fn an_asset_is_created_with_existing_and_new_tags(pool: PgPool) {
        let tenant_id = insert_test_tenant(&pool).await;
        let other_tenant = insert_test_tenant(&pool).await;
        let command = PostgresAssetCommand::new(pool.clone());
        let query = PostgresAssetQuery::new(pool.clone());
        let tags = PostgresTags::new(pool);
        let tool = tags
            .ensure_tag(tenant_id, TagName::from("Tool"))
            .await
            .unwrap();
        tags.ensure_tag(other_tenant, TagName::from("Metal"))
            .await
            .unwrap();

        let spanner = command
            .create_asset(tenant_id, tagged("Spanner", &["TOOL", "metal", "tool"]))
            .await
            .unwrap();

        assert_eq!(tag_names(&spanner.tags), ["metal", "Tool"]);
        assert_eq!(spanner.tags[1], tool);
        let stored = query
            .get_asset_by_id(tenant_id, spanner.asset.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.tags, spanner.tags);
        assert_eq!(tags.list_tags(tenant_id, None).await.unwrap(), spanner.tags);
    }

    #[sqlx::test]
    async fn an_asset_and_its_tags_are_saved_together_or_not_at_all(pool: PgPool) {
        let tenant_id = insert_test_tenant(&pool).await;
        let command = PostgresAssetCommand::new(pool.clone());
        let query = PostgresAssetQuery::new(pool.clone());
        let tags = PostgresTags::new(pool);

        // Postgres rejects NUL in text, so the second tag fails after the asset and first tag.
        let bad_tag = tagged("Spanner", &["metal", "tool\0"]);
        let bad_parent = NewAsset {
            parent: Some(AssetId::from(999)),
            ..tagged("Spanner", &["metal"])
        };
        let tag_failure = command.create_asset(tenant_id, bad_tag).await;
        let asset_failure = command.create_asset(tenant_id, bad_parent).await;

        assert!(matches!(tag_failure, Err(AssetCommandError::Persist(_))));
        assert_eq!(asset_failure, Err(AssetCommandError::ParentNotFound));
        assert_eq!(query.list_active_assets(tenant_id).await.unwrap(), []);
        assert_eq!(tags.list_tags(tenant_id, None).await.unwrap(), []);
    }

    fn add_tags(names: &[&str]) -> PartialAsset {
        PartialAsset {
            add_tags: names.iter().copied().map(TagName::from).collect(),
            ..Default::default()
        }
    }

    #[sqlx::test]
    async fn added_tags_join_the_existing_ones_and_other_changes(pool: PgPool) {
        let tenant_id = insert_test_tenant(&pool).await;
        let command = PostgresAssetCommand::new(pool.clone());
        let query = PostgresAssetQuery::new(pool);
        let garage = create_container(&command, tenant_id, "Garage", None).await;
        let spanner = command
            .create_asset(tenant_id, tagged("Spanner", &["Tool"]))
            .await
            .unwrap()
            .asset
            .id;

        let changes = PartialAsset {
            description: Some(AssetDescription::parse("Chrome")),
            parent: Some(Some(garage)),
            ..add_tags(&["TOOL", "metal", "Metal"])
        };
        command
            .update_asset(tenant_id, spanner, changes)
            .await
            .unwrap();

        let found = query.get_asset_by_id(tenant_id, spanner).await;
        let found = found.unwrap().unwrap();
        assert_eq!(tag_names(&found.tags), ["metal", "Tool"]);
        assert_eq!(found.asset.description, AssetDescription::parse("Chrome"));
        assert_eq!(found.asset.parent, Some(garage));
    }

    #[sqlx::test]
    async fn removed_tags_come_off_only_that_asset(pool: PgPool) {
        let tenant_id = insert_test_tenant(&pool).await;
        let command = PostgresAssetCommand::new(pool.clone());
        let query = PostgresAssetQuery::new(pool);
        let mut ids = Vec::new();
        for name in ["Spanner", "Drill"] {
            let asset = tagged(name, &["Tool", "metal", "Old"]);
            let created = command.create_asset(tenant_id, asset).await.unwrap();
            ids.push(created.asset.id);
        }

        let changes = PartialAsset {
            name: Some(AssetName::from("Wrench")),
            remove_tags: ["TOOL", "old", "unknown"].map(TagName::from).to_vec(),
            ..add_tags(&["new", "OLD"])
        };
        command
            .update_asset(tenant_id, ids[0], changes)
            .await
            .unwrap();

        let found = query.list_active_assets(tenant_id).await.unwrap();
        let tags_of = |id| {
            let found = found.iter().find(|found| found.asset.id == id).unwrap();
            (found.asset.name.as_str(), tag_names(&found.tags))
        };
        assert_eq!(tags_of(ids[0]), ("Wrench", vec!["metal", "new", "Old"]));
        assert_eq!(tags_of(ids[1]), ("Drill", vec!["metal", "Old", "Tool"]));
    }

    #[sqlx::test]
    async fn tags_stay_on_if_another_change_fails(pool: PgPool) {
        let tenant_id = insert_test_tenant(&pool).await;
        let command = PostgresAssetCommand::new(pool.clone());
        let query = PostgresAssetQuery::new(pool);
        let spanner = command
            .create_asset(tenant_id, tagged("Spanner", &["Tool"]))
            .await
            .unwrap();

        // Postgres rejects NUL in text, so adding fails after the tag is removed.
        let changes = PartialAsset {
            remove_tags: vec![TagName::from("Tool")],
            ..add_tags(&["metal\0"])
        };
        let result = command
            .update_asset(tenant_id, spanner.asset.id, changes)
            .await;

        assert!(matches!(result, Err(AssetCommandError::Persist(_))));
        let stored = query.get_asset_by_id(tenant_id, spanner.asset.id).await;
        assert_eq!(stored.unwrap().unwrap().tags, spanner.tags);
    }

    #[sqlx::test]
    async fn an_update_is_saved_whole_or_not_at_all(pool: PgPool) {
        let tenant_id = insert_test_tenant(&pool).await;
        let command = PostgresAssetCommand::new(pool.clone());
        let query = PostgresAssetQuery::new(pool.clone());
        let tags = PostgresTags::new(pool);
        let spanner = create(&command, tenant_id, "Spanner", None).await;
        let before = query.get_asset_by_id(tenant_id, spanner).await.unwrap();
        let describe = |changes| PartialAsset {
            description: Some(AssetDescription::parse("Chrome")),
            ..changes
        };

        // Postgres rejects NUL in text, so the second tag fails after the update and first tag.
        let bad_tag = describe(add_tags(&["metal", "tool\0"]));
        let bad_parent = PartialAsset {
            parent: Some(Some(AssetId::from(999))),
            ..describe(add_tags(&["metal"]))
        };
        let outdated = PartialAsset {
            expected: ExpectedAsset {
                description: Some(AssetDescription::parse("Rusty")),
                ..Default::default()
            },
            ..describe(add_tags(&["metal"]))
        };
        let tag_failure = command.update_asset(tenant_id, spanner, bad_tag).await;
        let parent_failure = command.update_asset(tenant_id, spanner, bad_parent).await;
        let outdated = command.update_asset(tenant_id, spanner, outdated).await;

        assert!(matches!(tag_failure, Err(AssetCommandError::Persist(_))));
        assert_eq!(parent_failure, Err(AssetCommandError::ParentNotFound));
        assert_eq!(outdated, Err(AssetCommandError::ChangedMeanwhile));
        assert_eq!(
            query.get_asset_by_id(tenant_id, spanner).await.unwrap(),
            before
        );
        assert_eq!(tags.list_tags(tenant_id, None).await.unwrap(), []);
    }

    #[sqlx::test]
    async fn only_one_of_two_changes_based_on_the_same_location_is_saved(pool: PgPool) {
        let tenant_id = insert_test_tenant(&pool).await;
        let command = PostgresAssetCommand::new(pool.clone());
        let garage = create_container(&command, tenant_id, "Garage", None).await;

        for _ in 0..20 {
            let spanner = create(&command, tenant_id, "Spanner", Some(garage)).await;
            let take_out = || PartialAsset {
                expected: ExpectedAsset {
                    parent: Some(Some(garage)),
                    ..Default::default()
                },
                ..move_to(None)
            };
            let (first, second) = tokio::join!(
                command.update_asset(tenant_id, spanner, take_out()),
                command.update_asset(tenant_id, spanner, take_out()),
            );
            let results = [first, second];
            assert!(results.contains(&Ok(())));
            assert!(results.contains(&Err(AssetCommandError::ChangedMeanwhile)));
        }
    }

    #[sqlx::test]
    async fn simultaneous_saves_share_their_new_tags(pool: PgPool) {
        let tenant_id = insert_test_tenant(&pool).await;
        let command = PostgresAssetCommand::new(pool.clone());
        let tags = PostgresTags::new(pool);

        for round in 0..20 {
            let names = ["a", "b", "c", "d"].map(|name| format!("{name}{round}"));
            let forwards: Vec<_> = names.iter().map(String::as_str).collect();
            let backwards: Vec<_> = forwards.iter().rev().copied().collect();
            let (first, second) = tokio::join!(
                command.create_asset(tenant_id, tagged("Spanner", &forwards)),
                command.create_asset(tenant_id, tagged("Drill", &backwards)),
            );
            let (first, second) = (first.unwrap(), second.unwrap());
            assert_eq!(tag_names(&first.tags), forwards);
            assert_eq!(first.tags, second.tags);
        }

        assert_eq!(tags.list_tags(tenant_id, None).await.unwrap().len(), 80);
    }

    #[sqlx::test]
    async fn replacing_tags_races_safely_with_adding_them(pool: PgPool) {
        let tenant_id = insert_test_tenant(&pool).await;
        let command = PostgresAssetCommand::new(pool.clone());
        let query = PostgresAssetQuery::new(pool.clone());
        let tags = PostgresTags::new(pool);
        let mut ids = Vec::new();
        for name in ["d", "b", "c", "a"] {
            let tag = tags.ensure_tag(tenant_id, TagName::from(name)).await;
            ids.push(tag.unwrap().id);
        }
        let add = || PartialAsset {
            add_tags: ["a", "b", "c", "d"].map(TagName::from).to_vec(),
            ..Default::default()
        };

        for _ in 0..50 {
            let id = create(&command, tenant_id, "Spanner", None).await;
            let (all, added, first, last) = tokio::join!(
                tags.set_asset_tags(tenant_id, id, ids.clone()),
                command.update_asset(tenant_id, id, add()),
                tags.set_asset_tags(tenant_id, id, vec![ids[0]]),
                tags.set_asset_tags(tenant_id, id, vec![ids[3]]),
            );
            assert_eq!((all, first, last), (Ok(()), Ok(()), Ok(())));
            assert_eq!(added, Ok(()));

            let stored = query.get_asset_by_id(tenant_id, id).await.unwrap().unwrap();
            let stored = tag_names(&stored.tags);
            assert!(
                [vec!["a", "b", "c", "d"], vec!["a"], vec!["d"]].contains(&stored),
                "{stored:?}"
            );
        }
    }

    #[sqlx::test]
    async fn ensure_tag_normalizes_case(pool: PgPool) {
        let tenant_id = insert_test_tenant(&pool).await;
        let tags = PostgresTags::new(pool);
        let first = tags
            .ensure_tag(tenant_id, TagName::parse("Electronics").unwrap())
            .await
            .unwrap();
        let second = tags
            .ensure_tag(tenant_id, TagName::parse("electronics").unwrap())
            .await
            .unwrap();
        assert_eq!(first.id, second.id);
        assert_eq!(first.name.as_str(), "Electronics");
    }

    #[sqlx::test]
    async fn set_asset_tags_rejects_tag_from_other_tenant(pool: PgPool) {
        let tenant_a = insert_test_tenant(&pool).await;
        let tenant_b = insert_test_tenant(&pool).await;
        let command = PostgresAssetCommand::new(pool.clone());
        let tags = PostgresTags::new(pool.clone());
        let asset = create(&command, tenant_a, "Thing", None).await;
        let foreign = tags
            .ensure_tag(tenant_b, TagName::parse("orphan").unwrap())
            .await
            .unwrap();
        let err = tags
            .set_asset_tags(tenant_a, asset, vec![foreign.id])
            .await
            .unwrap_err();
        assert_eq!(err, TagCommandError::TagNotFound);
    }

    #[sqlx::test]
    async fn asset_queries_include_joined_tags(pool: PgPool) {
        let tenant_id = insert_test_tenant(&pool).await;
        let command = PostgresAssetCommand::new(pool.clone());
        let tags = PostgresTags::new(pool.clone());
        let asset = create(&command, tenant_id, "Camera", None).await;
        let tag = tags
            .ensure_tag(tenant_id, TagName::parse("photo").unwrap())
            .await
            .unwrap();
        tags.set_asset_tags(tenant_id, asset, vec![tag.id])
            .await
            .unwrap();

        let query = PostgresAssetQuery::new(pool.clone());
        let by_id = query
            .get_asset_by_id(tenant_id, asset)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(by_id.tags.len(), 1);
        assert_eq!(by_id.tags[0].name.as_str(), "photo");

        let listed = query.list_active_assets(tenant_id).await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].tags.len(), 1);
    }

    #[sqlx::test]
    async fn list_tags_prefix_matches_normalized(pool: PgPool) {
        let tenant_id = insert_test_tenant(&pool).await;
        let tags = PostgresTags::new(pool);
        tags.ensure_tag(tenant_id, TagName::parse("apple").unwrap())
            .await
            .unwrap();
        tags.ensure_tag(tenant_id, TagName::parse("application").unwrap())
            .await
            .unwrap();
        tags.ensure_tag(tenant_id, TagName::parse("banana").unwrap())
            .await
            .unwrap();
        let apple_prefixed = tags.list_tags(tenant_id, Some("app")).await.unwrap();
        assert_eq!(apple_prefixed.len(), 2);
        let all = tags.list_tags(tenant_id, None).await.unwrap();
        assert_eq!(all.len(), 3);
    }

    #[sqlx::test]
    async fn reads_report_database_errors(pool: PgPool) {
        let tenant_id = insert_test_tenant(&pool).await;
        let assets = PostgresAssetQuery::new(pool.clone());
        let tags = PostgresTags::new(pool.clone());
        let search = AssetSearchQuery {
            name: Some("Camera".into()),
            ..Default::default()
        };
        let id = AssetId::from(1);
        pool.close().await;

        assert!(assets.get_asset_by_id(tenant_id, id).await.is_err());
        assert!(assets.list_active_assets(tenant_id).await.is_err());
        assert!(assets.search_assets(tenant_id, &search).await.is_err());
        assert!(assets.list_child_assets(tenant_id, id).await.is_err());
        assert!(tags.list_tags(tenant_id, None).await.is_err());
    }
}
