-- Keeps a claim held during the upgrade, so its draft can be taken over, not left processing.
ALTER TABLE draft_claim RENAME TO queue_claim;
ALTER TABLE queue_claim RENAME COLUMN draft_id TO entry_id;
ALTER TABLE queue_claim ADD COLUMN kind TEXT NOT NULL DEFAULT 'draft';
ALTER TABLE queue_claim ALTER COLUMN kind DROP DEFAULT;
