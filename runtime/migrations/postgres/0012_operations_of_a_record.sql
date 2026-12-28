-- What the last operation for an account said about its sign-in.
CREATE INDEX operations_subject ON operations (subject, ended_at);
