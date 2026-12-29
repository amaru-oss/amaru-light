-- When the attempt has to be over, however often its Lease is renewed.
ALTER TABLE leases ADD COLUMN deadline TIMESTAMPTZ;

CREATE INDEX leases_deadline ON leases (deadline) WHERE ended_at IS NULL;
