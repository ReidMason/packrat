-- The kind says which table entry_id points into. A claim held during the upgrade is kept, so that
-- it is taken over once its server goes silent and its draft is not left processing.
ALTER TABLE draft_claim RENAME TO queue_claim;
ALTER TABLE queue_claim RENAME COLUMN draft_id TO entry_id;
ALTER TABLE queue_claim ADD COLUMN kind TEXT NOT NULL DEFAULT 'draft';
ALTER TABLE queue_claim ALTER COLUMN kind DROP DEFAULT;
