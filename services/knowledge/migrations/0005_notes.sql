-- The user's notes folder, mirrored by Jarvis Desktop so memory search finds
-- notes too. Each list item or paragraph of a note is one entry.
CREATE TABLE note_files (
    file text PRIMARY KEY,
    hash text NOT NULL,
    updated_at timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE note_entries (
    id uuid PRIMARY KEY,
    file text NOT NULL REFERENCES note_files(file) ON DELETE CASCADE,
    position int NOT NULL,
    heading text,
    text text NOT NULL,
    search_vector tsvector GENERATED ALWAYS AS
        (to_tsvector('english', coalesce(heading, '') || ' ' || text)) STORED,
    -- No fixed dimension: the model name says which vectors belong together.
    embedding vector,
    embedding_model text
);
CREATE INDEX note_entries_file ON note_entries(file);
CREATE INDEX note_entries_search ON note_entries USING gin(search_vector);
