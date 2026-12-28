use std::collections::HashMap;

use async_trait::async_trait;
use jiff_sqlx::Timestamp;
use packrat_application::{
    AssetCommandError, AssetCommandPort, AssetQueryError, AssetQueryPort, AssetSearchQuery,
    AssetWithTags,
};
use packrat_domain::aggregates::partial_asset::PartialAsset;
use packrat_domain::asset::{
    Asset, AssetDescription, AssetId, AssetName, AssetTimestamp, NewAsset,
};
use packrat_domain::tag::{Tag, TagId, TagName};
use packrat_domain::tenant::TenantId;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;

use crate::timestamp::{from_db, to_db};

struct AssetRow {
    id: i64,
    tenant_id: i64,
    name: String,
    description: Option<String>,
    parent_id: Option<i64>,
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

fn query_error(err: sqlx::Error) -> AssetQueryError {
    AssetQueryError::Infrastructure(err.to_string())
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
    ) -> Result<Asset, AssetCommandError> {
        let tid = i64::from(tenant_id);
        if let Some(pid) = new_asset.parent {
            let row_tid: Option<i64> = sqlx::query_scalar!(
                "SELECT tenant_id FROM assets WHERE id = $1 AND deleted IS NULL",
                i64::from(pid),
            )
            .fetch_optional(&self.pool)
            .await
            .map_err(persist_error)?;
            match row_tid {
                Some(t) if t == tid => {}
                Some(_) => return Err(AssetCommandError::ParentInAnotherTenant),
                None => return Err(AssetCommandError::ParentNotFound),
            }
        }

        let created = AssetTimestamp::now();
        let id: i64 = sqlx::query_scalar!(
            r#"INSERT INTO assets (name, description, parent_id, created, tenant_id)
               VALUES ($1, $2, $3, $4, $5)
               RETURNING id"#,
            new_asset.name.as_str(),
            new_asset.description.as_ref().map(AssetDescription::as_str),
            new_asset.parent.map(i64::from),
            to_db(created) as _,
            tid,
        )
        .fetch_one(&self.pool)
        .await
        .map_err(persist_error)?;

        Ok(new_asset.into_asset(AssetId::from(id), tenant_id, created))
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

            let parent_tenant = sqlx::query_scalar!(
                "SELECT tenant_id FROM assets WHERE id = $1 AND deleted IS NULL",
                parent,
            )
            .fetch_optional(&mut *tx)
            .await
            .map_err(persist_error)?;
            match parent_tenant {
                Some(t) if t == tid => {}
                Some(_) => return Err(AssetCommandError::ParentInAnotherTenant),
                None => return Err(AssetCommandError::ParentNotFound),
            }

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

        let result = sqlx::query!(
            r#"UPDATE assets
               SET name = COALESCE($1, name),
                   description = CASE WHEN $2 THEN $3 ELSE description END,
                   parent_id = CASE WHEN $4 THEN $5 ELSE parent_id END
               WHERE id = $6 AND tenant_id = $7 AND deleted IS NULL"#,
            changes.name.map(String::from),
            changes.description.is_some(),
            changes.description.flatten().map(String::from),
            changes.parent.is_some(),
            changes.parent.flatten().map(i64::from),
            id,
            tid,
        )
        .execute(&mut *tx)
        .await
        .map_err(persist_error)?;

        if result.rows_affected() == 0 {
            return Err(AssetCommandError::NotFound);
        }

        tx.commit().await.map_err(persist_error)
    }

    async fn delete_asset(
        &self,
        tenant_id: TenantId,
        id: AssetId,
    ) -> Result<(), AssetCommandError> {
        let tid = i64::from(tenant_id);
        let is_a_parent: bool = sqlx::query_scalar!(
            "SELECT EXISTS (SELECT 1 FROM assets WHERE parent_id = $1 AND deleted IS NULL AND tenant_id = $2) as \"exists!\"",
            i64::from(id),
            tid,
        )
        .fetch_one(&self.pool)
        .await
        .map_err(persist_error)?;

        if is_a_parent {
            return Err(AssetCommandError::HasChildren);
        }

        let result = sqlx::query!(
            "UPDATE assets SET deleted = NOW() WHERE id = $1 AND tenant_id = $2 AND deleted IS NULL",
            i64::from(id),
            tid,
        )
        .execute(&self.pool)
        .await
        .map_err(persist_error)?;

        if result.rows_affected() == 0 {
            return Err(AssetCommandError::NotFound);
        }

        Ok(())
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
            r#"SELECT id, tenant_id, name, description, parent_id, created AS "created: Timestamp", deleted AS "deleted: Timestamp" FROM assets WHERE id = $1 AND tenant_id = $2"#,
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
            r#"SELECT id, tenant_id, name, description, parent_id, created AS "created: Timestamp", deleted AS "deleted: Timestamp" FROM assets WHERE deleted IS NULL AND tenant_id = $1 ORDER BY (parent_id IS NULL) DESC, LOWER(name) ASC"#,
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
            r#"SELECT id, tenant_id, name, description, parent_id, created AS "created: Timestamp", deleted AS "deleted: Timestamp" FROM assets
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
            r#"SELECT id, tenant_id, name, description, parent_id, created AS "created: Timestamp", deleted AS "deleted: Timestamp" FROM assets WHERE deleted IS NULL AND tenant_id = $1 AND parent_id = $2 ORDER BY LOWER(name) ASC"#,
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

        let parent = create(&command, tenant_id, "Parent", None).await;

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
            .unwrap();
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
            .id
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
        let garage = create(&command, tenant_id, "Garage", None).await;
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
        let garage = create(&command, tenant_id, "Garage", None).await;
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
    async fn moving_rejects_descendants_and_unusable_parents(pool: PgPool) {
        let tenant_id = insert_test_tenant(&pool).await;
        let other_tenant = insert_test_tenant(&pool).await;
        let command = PostgresAssetCommand::new(pool);
        let garage = create(&command, tenant_id, "Garage", None).await;
        let toolbox = create(&command, tenant_id, "Toolbox", Some(garage)).await;
        let spanner = create(&command, tenant_id, "Spanner", Some(toolbox)).await;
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
        let a = create(&command, tenant_id, "A", None).await;
        let b = create(&command, tenant_id, "B", None).await;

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
