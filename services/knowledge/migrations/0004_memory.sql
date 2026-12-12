-- Memory search: tags, keyword index and local embeddings. Existing facts stay;
-- they get embedded in the background once an embedding model is available.
ALTER TABLE facts ADD COLUMN tags text[] NOT NULL DEFAULT '{}';
ALTER TABLE facts ADD COLUMN created_at timestamptz NOT NULL DEFAULT now();
ALTER TABLE facts ADD COLUMN search_vector tsvector GENERATED ALWAYS AS
    (setweight(to_tsvector('english', replace(replace(key, '.', ' '), '-', ' ')), 'A')
     || to_tsvector('english', text)) STORED;
-- No fixed dimension: the model name says which vectors belong together.
ALTER TABLE facts ADD COLUMN embedding vector;
ALTER TABLE facts ADD COLUMN embedding_model text;
CREATE INDEX facts_search ON facts USING gin(search_vector);
CREATE INDEX facts_tags ON facts USING gin(tags);
