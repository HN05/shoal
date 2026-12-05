-- The spaces in which an agent has started, which the agent queue's
-- ranking reads instead of the journal's history. A space keeps its mark
-- while the journal keeps its events, so a restored space keeps it too.
CREATE TABLE started_spaces (space_id TEXT PRIMARY KEY) WITHOUT ROWID;

INSERT INTO started_spaces(space_id)
    SELECT space FROM log
    WHERE class='journal' AND kind='agent_started' AND space IS NOT NULL
    UNION
    SELECT log_blocks.space FROM log_blocks
        JOIN log_block_kinds ON log_block_kinds.block=log_blocks.id
    WHERE log_blocks.class='journal' AND log_block_kinds.kind='agent_started'
        AND log_blocks.space IS NOT NULL;
