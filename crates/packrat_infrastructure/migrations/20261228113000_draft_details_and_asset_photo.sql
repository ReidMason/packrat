ALTER TABLE drafts
    ADD COLUMN name TEXT,
    ADD COLUMN description TEXT,
    ADD COLUMN tags TEXT[] NOT NULL DEFAULT '{}',
    ADD COLUMN is_container BOOLEAN NOT NULL DEFAULT FALSE;

ALTER TABLE assets ADD COLUMN photo_id BIGINT REFERENCES photos (id);

CREATE INDEX assets_photo_id_idx ON assets (photo_id);
