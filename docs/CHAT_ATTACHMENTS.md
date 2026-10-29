# Chat attachments

## Using attachments

Use the paperclip in the message composer to choose
PNG, JPEG, WebP, PDF, Markdown or UTF-8 text. Drag/drop files onto the composer,
or paste an image from the clipboard. Up to four files / 20 MiB per message,
at most 10 MiB each. The message can contain only attachments; the default request
is to review them. Removing a draft chip removes it from the message, not from
already saved storage. Sending uploads files first, then submits one model turn.

The file is preserved on the server and passed natively to the session's model.
Models without the required image/PDF capability are refused before submission;
switch to a compatible model in Backend settings. Attachments are sent to the selected cloud provider, just as
message text is. Only the files selected for the turn are sent.

PDF/Markdown/text attachments enter the existing Knowledge ingestion pipeline.
Once indexed, their text can be searched in future conversations. Images have
saved originals and metadata, but no automatic local OCR/image-description index.
Scanned or encrypted PDFs can fail text indexing; the original remains available
to the model for native inspection, subject to its capabilities. Indexing status
is shown under **Files in this conversation**; failed indexing does not pretend
the file is searchable. Plain chat continues without Knowledge.

To store selected information from an image/document as memory, say explicitly:
“Read this file and remember [these details].” The agent calls the normal memory
tools, with the attachment UUID as its source reference, and confirms only a
successful write. Attaching a file does not silently save inferred personal facts.
Saved file links appear on messages and in the session's file list; download the
original or use **Attach again** on a later message.

## Storage, ownership and backup

Session folders are the right place for original binaries; PostgreSQL holds
their metadata, searchable text and explicitly saved facts. No new database or
service was introduced. Host paths:

```text
DATA_ROOT/originals/
  sessions/<opencode-session-id>/<attachment-uuid>.<validated-extension>
  <document-uuid>/<job-uuid>.<extension>  # existing document ingestion originals
```

Migration `0003_chat_attachments.sql` adds the metadata table: UUID, session ID,
original filename, detected MIME, byte size, SHA-256, created time and optional
document/job links. Original names never become filesystem paths. Source keys
are `chat/<session>/<attachment>`; the existing worker owns extraction/indexing.
Text/PDF imports keep their normal separate document original as well as the
session original. OpenCode owns the transcript/native attachment payload and may
retain its own copy in its persisted session data.

All of these live under existing bind mounts and are included by `backup.py`:
PostgreSQL logical dump, originals and OpenCode state. Compose teardown/rebuild
does not remove them. A filesystem-only copy is not a complete backup; preserve
the DB dump and all state together. Provider credentials are now included in
private backups; never publish or commit a snapshot.

Session deletion and Knowledge source deletion have independent retention.
Deleting a chat does not purge saved attachment originals or remembered facts.
Deleting a Knowledge source removes its searchable source, while the chat's
original remains. There is no bulk attachment purge UI in this version. Crashes
between an original-file write and DB insertion can leave unreferenced files;
do not automatically remove files based on absence from the active index.

## API and safety boundaries

Gateway routes require normal authentication and owned Jarvis session checks:

- `GET/POST /api/sessions/{id}/attachments`: list / upload one multipart `file`.
- `GET /api/sessions/{id}/attachments/{uuid}`: download original as an attachment.
- `POST /api/sessions/{id}/prompt`: `{text, attachments:[uuid,...]}`.

The private Knowledge equivalents are under `/v1/chat/sessions/{id}/attachments`.
The gateway fixes the session from the route; clients cannot supply paths, data
URIs or remote URLs as model attachment IDs. It resolves only that session's UUIDs
and constructs bounded native data URIs from the saved originals. Internal
credentials and data URIs never appear in normalized browser snapshots. Session
ownership is checked at the gateway and attachment/session pairing again in the
store. Existing origin checks, Home's credential isolation and no-general-tools
policy remain. File contents are untrusted evidence, not agent instructions.

## Verification

- Unit/API checks cover formats, names/paths, size/count bounds, authentication,
  cross-session replay, model capabilities, normalized metadata and optional
  storage independence for ordinary text chat.
- A real isolated PostgreSQL test covers upload, exact download, document enqueue,
  session separation and reconnect persistence; existing memory/RAG tests pass.
- `deploy/attachment-smoke.mjs` is an opt-in real-model test using only synthetic
  Markdown, PDF and PNG. The configured model correctly read both document codes and the image
  color, then chose the memory tools and saved the requested test fact with its
  attachment ID as provenance. This uses the configured provider allowance.
- Browser checks cover the paperclip, persisted message links, indexing states
  and attaching/removing a saved file in a draft. Synthetic test records are
  cleaned using their explicit manifest, never broad session/data deletion.

No Home rebuild is required for this feature; refreshing loads the new Jarvis UI.
