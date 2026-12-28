-- edited_fields names the details a person has chosen, even if they chose to leave one empty.
ALTER TABLE drafts
    ADD COLUMN location_id BIGINT REFERENCES assets (id),
    ADD COLUMN edited_fields TEXT[] NOT NULL DEFAULT '{}';
