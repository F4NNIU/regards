-- mail.db migration 49: the UIDVALIDITY a folder's backfill came to its end
-- under (nothing left below its oldest stored message). The next backfill
-- pass of a folder still under that validity needs no search: it holds
-- nothing below. What can appear there — an old message given a label, on
-- Gmail — shows in the folder holding more than a sync can explain, which
-- clears the marker.

ALTER TABLE mailboxes ADD COLUMN backfilled_validity INTEGER;
