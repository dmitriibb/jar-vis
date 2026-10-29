CREATE TABLE facts (
 id uuid PRIMARY KEY,
 key text NOT NULL UNIQUE,
 text text NOT NULL,
 source_reference text NOT NULL,
 updated_at text NOT NULL
);
