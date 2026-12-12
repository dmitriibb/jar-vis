---
name: quick-note
description: Save a short note in the Jar-vis notes file. Use when the user asks for a note or to write something down in their notes, or to remember something while the jarvis_memory tools are unavailable.
---

# Quick note

Save what the user dictated as a note in the Jar-vis notes folder, `{{notes_dir}}`.

1. The file is `{{notes_dir}}/YYYY-MM-DD.md`, named for today's date. The folder already exists.
2. Add one bullet at the end of the file: `- HH:MM — <the note>`. Take the date and time from the `Local time:` line of the voice-mode note, or ask if there is none.
3. Read the file if it exists. Then change it with your file-changing tool: `patch` (Add File for a new file, Update File to append), or `edit`/`write` when you have those instead. You have one of them. Never use the shell for notes. Writing in `{{notes_dir}}` needs no permission; the shell does.
4. Keep the user's wording. Fix obvious speech-recognition mistakes, and nothing else.
5. Confirm in one short sentence, for example "Noted." Do not read the note back unless asked.
