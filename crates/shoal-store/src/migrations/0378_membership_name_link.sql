-- The link of its daemon run that brought a joined machine its name, and
-- the name's revision on that link, so a name an older link or an older
-- call brings never replaces a newer one.
ALTER TABLE hub_membership ADD COLUMN name_link INTEGER;
ALTER TABLE hub_membership ADD COLUMN name_revision INTEGER NOT NULL DEFAULT 0;
