-- A reviewer writes a pending review of each commit of a series at once;
-- the request refuses a reviewer that already writes one.
DROP INDEX reviews_pending;
CREATE UNIQUE INDEX reviews_pending ON reviews(workspace_id, opener, opener_id)
    WHERE state='pending' AND opener<>'reviewer';
