-- Originals live on the persistent filesystem; this database owns their identity
-- and links to the normal searchable document ingestion pipeline.
CREATE TABLE chat_attachments (
    id uuid PRIMARY KEY,
    session_id text NOT NULL,
    filename text NOT NULL,
    content_type text NOT NULL,
    storage_extension text NOT NULL,
    byte_size bigint NOT NULL CHECK (byte_size > 0 AND byte_size <= 10485760),
    checksum text NOT NULL,
    document_id uuid REFERENCES documents(id) ON DELETE SET NULL,
    job_id uuid REFERENCES ingestion_jobs(id) ON DELETE SET NULL,
    created_at bigint NOT NULL
);
CREATE INDEX chat_attachments_session ON chat_attachments(session_id, created_at);
