# PathKeep's landing page

A static site built with Astro: one page in English (`/`), Traditional
Chinese (`/zh-tw/`) and Simplified Chinese (`/zh-cn/`), published at
https://t41372.github.io/PathKeep/. It has its own `package.json` and
lockfile; nothing here is part of the app.

```sh
bun install
bun run dev       # http://127.0.0.1:4391/PathKeep/
bun run check     # astro check: types in .astro and .ts files
bun run build     # writes dist/, with the demo already built in public/app/
bun run preview   # serves dist/ on http://127.0.0.1:4391/PathKeep/
```

The demo in `public/app/` is built and committed (see The demo), so
building the site needs nothing outside this folder.

## Where things are

- `src/content/copy.ts` is the shape of every word on the page; the words
  are in `copy-en.ts`, `copy-zh-tw.ts` and `copy-zh-cn.ts`. A `|` marks
  where a line may break (see `src/components/Phrases.astro`), so Chinese
  headings never end on a single character.
- `src/components/` holds one component per section, plus `Painting.astro`
  (a painting behind a panel's content) and `Shot.astro` (the app's window
  over a painting).
- `src/styles/site.css` is the whole look. `fonts.css` loads the faces
  from Fontsource; body Chinese uses the system sans.
- The motion runs on [Motion](https://motion.dev) from the script in
  `src/layouts/Page.astro`: `scroll()` scrubs the opening card (the frame
  closing in, the window growing, the painting drifting) and `inView()`
  lets section heads and panels rise into place once. `site.css` holds
  every resting state, so with reduced motion or without script the page
  is simply still and fully visible.
- `public/paintings/` holds the paintings, `public/screens/` the pictures
  of the app (see The app's pictures), `public/brand/` the mark.
- `demo/` builds the demo that runs in the last window (see below).

## The paintings

Every painting is drawn in code by the lab in `hero-lab/`: a WebGL2
painter that mixes pigments with Kubelka–Munk on a simulated ribbed linen
(`hero-lab/src/presets.ts` has the recipes). It needs a Chrome install,
which renders on the GPU.

```sh
bun hero-lab/export-panels.ts    # paintings → public/paintings/<cut>-<width>.webp
bun hero-lab/export-social.ts    # share pictures → public/social/<slug>.jpg (needs the preview server)
bun hero-lab/gallery.ts --set pk # every preset on one page, in hero-lab/out/
```

`export-panels.ts` cuts each panel's picture out of a larger render, so
the calm band of each painting sits under the words set on it: ink on the
light bands, paper on the dark ones. If a panel's shape or its text
changes, check the text still lands on its band before changing the cut.

To paint a new one, add a recipe to `hero-lab/src/presets.ts` (a support,
the layers in the order a painter would lay them, then the light and the
grade), look at it with `bun hero-lab/render.ts <preset> --size 3840x2160`
or beside the others with `gallery.ts`, then give it a source and its cuts
in `export-panels.ts`. Every render uses a fixed seed, so a recipe always
paints the same picture. The recipes that did not make it onto the page
(the `cf-`, `wc-` and `pk-dawn` rounds) stay as starting points. Renders
land in `hero-lab/out/`, which git ignores.

## The app's pictures

Every picture of the app is its whole window, with a Mac's three buttons,
and the page never cuts one: `.window` in `site.css` has the pictures' own
shape, and the panel around it makes room. Cut to fit, they looked like
something was missing and unlike the app. `src/content/screens.ts` says
which screen goes where: the opening card shows browsing Home, with the
Agent space's History behind the other tab, and the feature wall four more.

They are taken from the demo, one set per language, so every word in them
is the app's own:

```sh
bun run preview                  # in another terminal, with the demo built into dist/
bun hero-lab/capture-screens.ts  # the demo → hero-lab/screens-in/<slug>/*.png
bun hero-lab/export-screens.ts   # → public/screens/<slug>/*.webp
```

Take them again after recording the demo again.

## The demo

The window in the demo section runs the real app: `demo/vite.config.ts`
builds `src/` as it is, and swaps the modules that reach the desktop
backend (`src/lib/ipc/bridge.ts`, `events.ts`, `search-stream.ts`, and the
Agent reads' `agent-read-stream.ts` and `agent-preview-stream.ts`) for
`demo/transport/`, matched by the file they resolve to. Nothing in `src/`
changes, and the desktop build never contains the swap. The page loads the
app (`/app/?lang=…`) into its window as the section comes near, on screens
at least 760 px wide; phones keep the picture and say the demo needs a
computer's screen. The loaded app stays inert, so the wheel scrolls the
page past it, until the visitor clicks the window; once the section has
scrolled away it is inert again.

The answers come from the recording in `public/app/recording/`: what the real backend
said while `demo/walk.ts` clicked through every screen, over synthetic
browsers and synthetic Agent tools (Claude Code, Codex, Pi, DeepSeek
Harness) set up the way onboarding's defaults leave them. The Agent tools
hold the fixture's presentable data, the kind meant for pictures: real
words where the tests' data has made-up ones, each conversation template
once, and none of the files the tests use to try the Backup page's notes
(an old or too-new format, a cut-off line, a record the app doesn't know,
an empty file). A format too new for the app would also put a "needs a
look" mark on the Background tasks button. `demo/backend.ts`
answers, in this order: a batch lookup (icons, preview images, stars) item
by item; the exact call; a History list or ⌘K word search worked out from
the recorded visits and pages; a page opened in a new tab; a change; an
Insights card's section from the batch it came in (a card reads its own
once its copy goes stale, after a backup, say); the same command with the
closest arguments. A search the walk never typed is
answered over every page the archive holds (the recording keeps the list).

Agent conversations are answered exactly or not at all: the closest
arguments would be another conversation, project or run, and a visitor
would read one conversation under another's title. So the walk opens every
saved conversation and subagent, reads each to its end with its facts
(each setting of the cost switches), and opens every day, project, range,
tool and list filter one at a time. An address that names no conversation
gets the backend's own "not found", recorded for a made-up id. ⌘K's
conversations and projects, and finding a project by name, folder or
remote, are worked out in the page from the recorded lists. Anything else
not recorded (two filters at once, an earlier version of a question, raw
records) says in the visitor's language that the demo can't show it.

Searching the conversations, and finding in one, works for any words: the
page looks them up itself, in the conversations the recording holds and by
the app's own rules (`demo/words.ts`). No answer is recorded. While
recording, `record.ts` asks the backend the same for every word said in
them, about 5,700 questions, and writes no recording if one answer differs
(`demo/answers.ts`). In three conversations the app's search reads more
than the reader shows: turns the person took back, and the start a resumed
transcript copied. The recording doesn't hold those, so the demo doesn't
find them.

Nothing a visitor does is saved, and nothing says so either: a change (a
setting, a star, a note, the backup schedule, Back up now; on a
conversation a star, putting it away, the trash, a new title; a project's
name and place; the AI access switches) is answered the
way the backend answers one that went through, built from the request over
what the recording says now (`demo/writes.ts`). The app shows it taken;
the next time it reads the same thing it gets the recording again, and a
reload starts over. Each answer is typed with the reply the app's client
declares, so a version that changes one fails `tsc -p demo`. A command the
demo cannot answer that way, such as importing, restoring or deleting the
archive, says in the visitor's language that the demo can't do it.

The demo's clock starts where the recording was made, because the app
asks for "today" and "the last 7 days" by its own clock. Insights use the
archive's time zone and match anywhere; the demo's settings say its owner
kept them there on the visitor's computer, so the app never offers to move
them. History's date presets follow the visitor's own zone, so elsewhere
they are worked out in the page.

The demo is frozen at the version it was recorded from: the built app and
its recording sit in git under `public/app/`, and a release does not touch
them. Record and build again only when the app's screens have changed
enough that the demo no longer looks like the app, or when a new feature
is worth showing (the Agent screens, for one). The About screen in the
demo shows which version and commit it is.

Record from a clean checkout of a released version: `record.ts` refuses a
backend built from another commit or from uncommitted changes in `src/` or
`src-tauri/`, and `build:demo` refuses to build when `src/` is not as it
was at the recording's commit (the app would ask for answers the
recording does not have), before it clears `public/app/`. It needs a debug
build of the app with the dev bridge, its worker beside it:

```sh
# From the repository root: the worker, staged where the app's build looks
# for it, then the app with the dev bridge.
cargo build --manifest-path src-tauri/Cargo.toml -p vault-worker --bin pathkeep-worker
cp src-tauri/target/debug/pathkeep-worker "src-tauri/binaries/pathkeep-worker-$(rustc --print host-tuple)"
cargo build --manifest-path src-tauri/Cargo.toml --features devtools-bridge

# Then here: about six minutes. The recording lands in demo/public/ (ignored
# by git) and build:demo copies it into public/app/ with the app.
bun run record:demo -- --backend ../src-tauri/target/debug/pathkeep-desktop
bun run build:demo && bun run check:demo
```

Record between 13:15 and 15:00 UTC, from a quarter past nine in the evening
in Taipei, the demo's time zone. The archive ends at the moment of the
recording: in the morning today is still empty, and the 30-day chart on
Home, the first picture on the page, ends at zero. And in those hours it is
the same date from America's west coast to Japan. At another time Home
shows some visitors two dates, because its heading follows their computer
and "On this day" follows the archive. `--zone` names another time zone for
a recording that can't wait; it can meet the first condition, rarely both.

Commit `public/app/` afterwards: the old build's hashed files go, the new
ones come. Building the demo needs the repository's own dependencies
(`bun install` at the root).

Record the one to commit on a Mac. The recorder also runs on Linux, for
trying a change to it: there PathKeep installs no backup schedule (people
set it up themselves), so the walk and the check leave the schedule out,
and paths are rewritten to the same Mac folders.

`record.ts` runs everything in a fresh folder under the system's temp
folder (on Linux a debug PathKeep window opens meanwhile), rewrites where
things were to a Mac user's own folders (`demo/scrub.ts`), and refuses to write the recording if
anything about the machine is left in it: home folder, user name, host
name, Git e-mail, this checkout and its remotes. Every folder an answer
names must be the Mac user's own or the app's, and every Git remote one of
the synthetic projects'; a record's or an attachment's bytes are decoded
and scanned too.

Real Agent conversations never reach a recording (`demo/guard.ts`). The
backend reads the Agent tools' folders under the home it is given, and
otherwise the real ones under your home folder, so `record.ts` writes the
synthetic tools into a fresh folder of its own, outside your home and any
Git checkout, and stops: before the backend starts, unless that folder
holds exactly what the fixture wrote and the backend is pointed at it;
before anything is saved, unless every folder the backend says it would
read is inside it; and before the recording is written, unless the archive
holds exactly the fixture's conversations and the recording names no
other. `check.ts` walks the built demo again and
fails on any answer the recording does not have, searches the
conversations and opens what it found, then makes a visitor's
changes and fails on any error the app shows; `--zone <IANA zone>` runs it
as a visitor elsewhere, where Insights must not offer to move. The walk goes by the English labels; the other
languages open every screen by its address.

## Checks

With `bun run preview` running:

```sh
bun hero-lab/page-check.ts           # every language at desktop, wide desktop and phone, as a visitor loads it
bun hero-lab/page-check.ts --webkit  # the same in WebKit, Safari's engine
bun hero-lab/pageshot.ts /zh-tw/     # full-page and phone screenshots into hero-lab/out/pages/
bun run check:demo                   # the built demo against its recording
../node_modules/.bin/tsc -p demo     # the demo's types, with the app's settings
```

GitHub's `Site` workflow (`.github/workflows/site.yml`) runs all of
these, after `bun run check` and the build, whenever something under
`site/` changes. The app's own gate doesn't reach this folder.

The repository's root Prettier formats the `.ts`, `.css` and Markdown files
here. Root ESLint skips this folder: `astro check` types the site itself
(`src/`), and the lab's Bun scripts in `hero-lab/` are checked by running
them.

## Publishing

GitHub Pages serves the site at https://t41372.github.io/PathKeep/. The
`Site` workflow (`.github/workflows/site.yml`) publishes it on every push
to `main` that touches `site/`: the `dist/` the Chrome job built and
checked goes out once both the Chrome and the WebKit checks pass. The
repository's Settings › Pages › Source has to be "GitHub Actions".

The site lives in the repository's folder, `/PathKeep/` (`base` in
`astro.config.mjs`). Every address the page writes for its own pages and
files goes through `src/content/address.ts`; the scripts in `hero-lab/`
reach the preview server through `hero-lab/preview.ts`, and
`page-check.ts` fails on any address that leaves the folder.

What GitHub Pages doesn't do: it sets no headers of ours, so the built
files keep GitHub's own short cache; and crawlers read `robots.txt` only at
the root of `t41372.github.io`, not in this folder, so the site has none.
As long as the root has none either, every crawler may read every page.

## Notes

- `typescript` is held at 6.x: `astro check` needs TypeScript's JavaScript
  API, which the native TypeScript 7 compiler does not ship yet
  ([withastro/roadmap#1321](https://github.com/withastro/roadmap/discussions/1321)).
  Move to 7 once `@astrojs/check` supports it.
- `bun audit` names `css-what` 7 (three moderate), which Astro brings in
  through SVGO. It only reads SVGO's own selectors while the site is
  built; nothing of it reaches a visitor. It goes away when SVGO moves to
  `css-what` 8.
- Set `site` in `astro.config.mjs` once the domain is known: the page then
  emits its canonical URL and the `hreflang` alternates between languages.
- The opening card's frame variable `--p` is written to the element's
  style on every scroll frame, not animated natively. In WebKit (seen in
  Playwright's WebKit 2248), when Motion's native animation drove the
  registered `--p`, the frame did not reliably redraw:
  `getComputedStyle(card).getPropertyValue('--p')` read `1` while the
  computed `clip-path` still held `calc(0 * …)`, so at 1920 px and on
  phones the card stayed full-screen past its foot.
- `hero-lab/page-check.ts --webkit` needs Playwright's own WebKit build
  (`bunx playwright install webkit` at the repository root). Firefox is not
  covered. Two things only WebKit did, both checked there: a message the
  app posts from an animation frame names the landing page itself as its
  `event.source` (so the page knows the demo by origin), and an inert frame
  still scrolls under the wheel (so `.shot__app[inert]` takes no pointer
  events).
