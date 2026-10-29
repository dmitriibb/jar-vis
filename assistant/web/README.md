# Jarvis Web

The same static UI is also packaged as [Jarvis Light for Windows](../light/README.md).
Native builds stage these files directly; keep all shared interface changes here.

Dashboard hosts can embed `/?widget=1&managed=1` through a same-origin proxy.
Managed mode hides connection controls and sends
`{type:'jarvis:resize', open:boolean, ready:boolean}` to its verified parent.
The host supplies server-side authentication. Relative asset/API paths allow
the embedded client to be updated independently. [Deployment](../../deploy/README.md).

Lightweight browser companion: floating pet, expandable chat, sessions, live answers, stop, permission replies, document uploads/import status, and clickable source citations. No Tauri or browser framework is required; the Node process serves static assets and proxies `/api` to Jarvis Server. No provider or knowledge credentials are shipped in assets.

## How to run

Requires Node.js 22.16+ and a running [Jarvis Server](../../services/server/README.md). No npm dependencies or installation step.

From `assistant/web`, copy `.env.example` to `.env` (`copy .env.example .env` on Windows, `cp .env.example .env` on macOS/Linux), then:

```sh
npm start
```

Open [http://localhost:47833](http://localhost:47833), click the pet, and enter `JARVIS_SERVER_TOKEN` from the **server** `.env`. The compact header contains four controls: recent sessions (ten latest), new session, settings, and minimize. Shift+Enter adds a new line. The Knowledge tab imports `.txt`, `.md`, and text-based `.pdf` files; reuse a source key to replace a document.

`.env` files are local and Git-ignored; `.env.example` files are committed. Restart after `.env` changes; UI default changes apply without a restart. Transcripts remain in OpenCode. Enable browser voice in Speech settings. Manage saved facts conversationally through MCP.

## Settings

- **Connection:** backend URL and API key/secret for this browser. Leave URL blank to use the web process's configured proxy, or enter a Jarvis Server origin such as `http://mini-pc:47832`. The URL is saved in local storage; the secret is saved only in this tab's session storage, bound to that URL. Changing the URL requires entering that backend's secret. Disconnect clears the saved secret. This field accepts a Jarvis Server secret, not a provider API key.
- **Backend:** available models from your existing OpenCode provider and Jarvis agent personalities. Defaults are shared by the connected backend and persist across restarts. The default agent is `jarvis-home-assistant`; `jarvis-study-companion` is another personality. You can apply selections to the current idle conversation as well as future sessions.
- **Speech:** independent Vosk STT / Piper TTS enable, English/Russian model selection, Save, Load and Unload. Hold the pet to listen and release to send; quick click still opens it. The speaker button mutes immediately and persists per browser. Test voice needs no AI provider. Microphones require trusted HTTPS (localhost is useful for development); embedded hosts must delegate microphone/autoplay. See [speech](../../services/speech/README.md).

For a direct backend URL, allow this Web page's exact origin in the server's `JARVIS_WEB_ORIGINS`. Remote connections should use HTTPS. The app streams with authenticated fetch, so no secret is placed in an SSE URL. No connection secrets are returned by the backend settings API or shipped in static assets.

## Embed on your own site

For same-site pages, add the site's exact origin to `JARVIS_EMBED_ORIGINS` in Web's `.env` and restart Web. Include:

```html
<script src="http://localhost:47833/embed.js" defer></script>
```

Use your actual Jarvis URL when hosting elsewhere. The loader inserts an isolated iframe and resizes it when the pet opens/closes. It validates both the sender origin and iframe window. The loader/host page receives no chat data or passwords. Framing is denied by default except on the same origin and your configured allowlist. Host CSP must allow the Jarvis script and iframe; use matching HTTPS schemes on HTTPS sites.

**Cross-site pairing is not implemented or verified.** Same-site embedding (for example ports on `localhost`, or same-scheme subdomains of one domain) remains the supported loader setup. Manual bearer connections do not establish compatibility with every site's CSP or browser storage restrictions; use the standalone page when embedding is blocked. Pairing/extension support remains M7; this loader is not a claim of working on arbitrary sites.

## Tests and size

```sh
npm test
```

There is no bundle/build step: the runtime serves HTML, CSS, JavaScript modules, and a small SVG pet. No CDN fonts, analytics, external scripts, or browser dependencies. API proxy tests check public-asset isolation, frame policy, and credential forwarding; the server's opt-in live test checks the full cloud/MCP path.

Settings → MCP servers configures independent backend connections, bearer authentication and enable switches. Refresh MCP reloads tools without rebuilding Jarvis. Available in standalone and Home-managed widget mode, including before AI-provider login.

Chat now accepts PNG/JPEG/WebP, PDF, Markdown and text through the paperclip, drag/drop or pasted images. Four files /20 MiB per message, 10 MiB each. Originals and metadata persist by session; document text is indexed, and image facts are remembered only on request. Download/re-attach through Files in this conversation. Attachments go to the configured cloud model. [Details](../../docs/CHAT_ATTACHMENTS.md).
