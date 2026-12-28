ALTER TABLE assets ADD COLUMN is_container BOOLEAN NOT NULL DEFAULT FALSE;

UPDATE assets
SET is_container = TRUE
WHERE id IN (SELECT parent_id FROM assets WHERE deleted IS NULL);
