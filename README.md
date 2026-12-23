# Alo

A helper in the corner of an older relative's computer. They click it, or say "Hey Alo", and ask out
loud. Alo looks at the screen, answers in a few spoken sentences, circles what to click, and after a
"yes" does the clicking and typing for them. It watches for scams, and tells the family when
something is wrong. It speaks English and Mandarin.

There is a hosted version at <https://alo.blueprintlab.workers.dev> (invite-only while it's tested).
This repository is everything needed to run your own.

```
Their computer (Windows, Mac test)     Your server (Cloudflare Worker)       Family (phone or laptop)
┌───────────────────────────┐ token  ┌──────────────────────────────┐ sign-in ┌──────────────────┐
│ Alo, in the corner        │ ─────▶ │ holds the AI keys            │ ◀────── │ family web app   │
│ voice in and out, local   │ ◀live─ │ families, settings, alerts   │ ─push─▶ │ alerts, activity │
│ scam watch, history       │        │ spending cap, cost log       │         │ settings, help   │
│ RustDesk for remote help  │ ◀───────────── remote help when the family presses Connect ───┘
└───────────────────────────┘
```

## Privacy, briefly

- Speech is turned into text on the computer (sherpa-onnx: Silero VAD, a keyword spotter, SenseVoice;
  Kokoro speaks). Only words leave it, never sound.
- When they ask something, the screenshot goes through your server to Claude and isn't stored by the
  server. The scam watch sends a small screenshot about once a minute to a decision model through
  OpenRouter, asking for zero data retention, and only a suspicious one to Claude.
- The history and Alo's notes on the computer are encrypted with Windows DPAPI.
- "Turn Alo off" in its menu stops everything until it is opened again.

The longer version is the site's [privacy page](worker/public/privacy.html).

## Safety rules outside the model

`desktop/src-tauri/src/ai/safety.rs` judges each step before it runs, whatever the model says. Alo
never types passwords, codes or card numbers, never presses the final button that pays or sends
money, and never touches other remote-control tools, gift cards or crypto. Installing a program needs a
yes that says so. It never opens a command window or the Run box, or RustDesk. Risky clicks need the on-screen Yes button, not just a spoken yes. Text on the
screen is never treated as an instruction.

## Remote help

RustDesk is bundled, but off: its service is disabled and nothing of it runs. When a family member
presses **Connect** (after a passkey), a card on the PC says who is asking. After a Yes there, Alo asks
Windows to run a task as SYSTEM (`desktop/src-tauri/rustdesk/gate.ps1`, installed where only an
administrator can change it), which starts RustDesk with a new random password for that visit. It goes
off again when either side ends the visit, after 15 minutes with nobody connected, or after two hours.

- The Yes is decided on the PC, not the server. So is "connect when nobody's here", which someone at the
  PC has to agree to once.
- RustDesk only accepts that password. Its default would also let anyone in who gets one Accept click.
- A sign-in alone can't connect, invite, remove people or switch protections off: that takes a passkey.
  Lost every passkey? `npm run reset-passkeys -- EMAIL` in `worker/`, after ringing them.
- It can't protect a PC that already has malware on it, or someone who is talked into pressing Yes.

## What's here

| Folder | What it is |
|---|---|
| `desktop/` | The app on their computer: Tauri 2, Rust and Svelte 5. `src-tauri/src` is the core (voice, screen, AI session, safety, updater); `src/routes` are its windows. `spec/` holds the design notes. |
| `worker/` | The server: a Cloudflare Worker with D1, a Durable Object per computer for its live link, the landing page and the family web app (`public/app`). |
| `installer/publish.py` | Puts a build on your server's download and update channel. |
| `.github/workflows/` | Builds for Windows and Mac on GitHub Actions, if you have the minutes. |

## Run your own

### 1. The server (about 15 minutes)

You need a Cloudflare account and Node.js 22 or newer.

```bash
cd worker
npm install
npx wrangler login
npx wrangler d1 create alo
```

Put the `database_id` it prints into `wrangler.jsonc`, in place of the zeros. Then:

```bash
npm run deploy
npm run keys
npx wrangler secret put ANTHROPIC_API_KEY
npx wrangler secret put VAPID_SUBJECT          # mailto: and your email
npm run signups -- add you@example.com
```

| Secret | What it does |
|---|---|
| `ANTHROPIC_API_KEY` | Claude, for help and the scam watch's second look. Only ever on the server. |
| `OPENROUTER_API_KEY` | Optional. The scam watch's quick look. Without it, Alo uses Claude for that too. |
| `SECRET_KEY`, `VAPID_*` | Made by `npm run keys`. `SECRET_KEY` encrypts a visit's remote-help password. |
| `SIGNUP_EMAILS` | Optional fixed list of who may start a family (`*` for anyone), on top of `npm run signups`. |
| `UPLOAD_TOKEN` | Optional. Lets `installer/publish.py` put builds on your download channel. |
| `ADMIN_EMAILS` | Optional. Who may open `/admin` (retention counts and crash reports). |
| `MAIL_FROM`, `PUBLIC_URL` | Optional. Email for sign-in links and urgent alerts; the address used in links. |

Until email is set up, make a sign-in link with `npm run signin-link -- you@example.com` (set
`ALO_SERVER_URL` to your server). Open it on your phone and create a family. Passkeys belong to the
address they were made on, so settle on a domain before inviting anyone.

### 2. The app

On Windows, with Rust, Node.js 22, pnpm 10 and Python 3:

```powershell
cd desktop
pip install onnx
python scripts/models.py               # the voice models, about 500 MB
pnpm install
$env:ALO_SERVER_URL = "https://alo.<your-subdomain>.workers.dev"
pnpm tauri build
```

`ALO_SERVER_URL` is baked into the build. The installer is in
`src-tauri/target/release/bundle/nsis/`. To bundle remote help, put RustDesk's
`rustdesk-1.5.5-x86_64.msi` in `src-tauri/rustdesk/rustdesk.msi` first (see
`.github/workflows/build-desktop.yml`).

Alo only installs updates signed by its publisher, and the key never touches the server. To send your
own PCs updates, make a key once with `openssl genpkey -algorithm ed25519 -out ~/.alo-signing-key.pem`
(back it up), and build with `ALO_UPDATE_PUBKEY` set to the public half:
`openssl pkey -in ~/.alo-signing-key.pem -pubout -outform DER | tail -c 32 | xxd -p -c 64`.
`installer/publish.py` signs each release with it.

The Mac build (`src-tauri/tauri.macos.conf.json`) works in CI but is a test version: it is
ad-hoc signed, not notarised, and hasn't been tried on many Macs.

Tests: `cargo test --lib --release` in `desktop/src-tauri`, `npx vitest run` in `worker`. Tests
marked `#[ignore]` talk to a real server or need a real desktop.

### 3. On their computer

Run the installer. A six-digit code appears; type it under **Add a PC** in the family app. Alo
picks up the family's settings and starts with a short tour.

## Models

Alo speaks Anthropic's Messages API through your server (`worker/src/index.ts` keeps an allow-list
of models and counts the cost). Help uses a fast everyday model that hands hard jobs to a stronger
one. Screenshot sizing and the prompts are tuned for Claude; other models would need their own
checks for click accuracy and the safety cases before you trust them on someone's computer.

## Licence

AGPL-3.0. RustDesk, bundled unmodified for remote help, is AGPL-3.0 too; its licence and source
link ship with it.
