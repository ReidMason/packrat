ALTER TABLE drafts
    ADD COLUMN model_problem TEXT CHECK (model_problem IN ('unreachable', 'refused'));

UPDATE drafts SET model_problem = 'refused' WHERE model_refused AND state <> 'failed';

ALTER TABLE drafts DROP COLUMN model_refused;
