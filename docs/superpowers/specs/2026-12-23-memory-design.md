# Memory: an app that knows more about you and your car every time

Status: approved by the owner on 2026-12-23. Step 1, saved chats, is built.
Steps 2 to 4 are not.

## The short version

**It is RAG, with a different kind of retrieval for each kind of data.**
Embeddings are one of three, used only for old conversations.

| Data | How the assistant gets it | Why |
|---|---|---|
| What is known: measured facts, your notes, your preferences | **All of it, in every question** | It is small. 48 notes are about 660 tokens |
| Numbers: codes, readings, visits | **A database query**, as a tool | "Is the soot load rising?" is arithmetic. Similar-looking text does not answer it |
| Old conversations | **Search by meaning**, with a small embedding model inside the app, as a tool | They grow without limit, and people never use the same words twice |

No model is trained. The app gets smarter because what it knows grows, and
because what it is given for each question gets better.

## What exists today

Checked in the code and in a copy of the owner's data (schema 9):

- **Chats are not kept.** The tables `agent_traces` and `diagnoses` were made
  for this, and nothing has ever written to them.
- **Facts are kept well.** The ledger never loses one, merges across devices,
  notices contradictions and can undo. It already accepts a person's statement
  (`user_statement`), stored apart from measurements. No screen offers it.
- **The assistant already misses some.** At most 24 facts reach a prompt
  (`MAX_IN_PROMPT`). The F-250 has 31 stored, and the assistant has no way to
  ask for the ones left out.
- **Visits are rich and unreadable.** 5 visits are 8,763 events and 1,063
  readings. The assistant sees none of it once a visit is over.
- **Sync carries all of the above** through the owner's Google Drive.

## Which search: measured, not assumed

48 invented notes about a truck, and 30 questions worded differently from the
notes on purpose ("which wheel had the TPMS problem", "¿qué aceite usa la
camioneta?"). How often the right note was among the first five:

| Method | Found |
|---|---|
| Keywords, as typed (SQLite FTS5) | 9 of 30 |
| Keywords chosen by a model (qwen3 14b) | 23 of 30 |
| Embeddings, on a server (nomic-embed-text) | 28 of 30 |
| Embeddings, small enough for the app (all-MiniLM-L6-v2, 8 bit, 23 MB) | **27 of 30** |
| The same, with car abbreviations spelled out | **29 of 30** |
| The same small model, joined with keywords as typed | 25 of 30 |
| Giving the model every note | nothing to miss |

So: give it everything while everything fits, and when it no longer does,
search by meaning with a model that ships in the app. It gives up almost
nothing against a server, and it works with any provider, or none. Ordinary
keywords made it worse, so they are left to what has to match exactly: codes
and part numbers.

The abbreviations (EGR, DEF and four more) were chosen after seeing what was
missed, so 29 is flattering. The one still missed is in Spanish, which that
model was not made for.

This is a small test on invented notes, written to be hard for keywords. It is
enough to choose a direction and not enough to promise a rate. It becomes a
test in the repository, and grows with real misses.

## Architecture

```mermaid
flowchart LR
  subgraph Capture
    C[Chat]
    V[Visit recording]
    M[Measured facts]
  end
  subgraph Stored and synced
    CH[(chats)]
    L[(fact ledger: car + person)]
    R[(recordings)]
  end
  subgraph Worked out on each device
    D[visit digests]
    X[search index]
  end
  C --> CH
  C -- "Remember this? Yes" --> L
  M --> L
  V --> R --> D
  CH --> X
  L --> P[In every question]
  D --> P
  D --> T[Tools the assistant calls]
  X --> T
  P --> A[Assistant]
  T --> A
```

**One rule decides what syncs:** what cannot be worked out again is stored as
plain text and rows, and synced. What can (digests, keyword index, embeddings)
is built on each device and never synced, so a better embedding model later
means rebuilding an index rather than migrating data.

## Storage (migration 10)

```sql
CREATE TABLE chats (
    id         TEXT PRIMARY KEY,
    vin        TEXT,            -- null until a car is known
    session_id TEXT,            -- the visit, when there was one
    started_at TEXT NOT NULL,
    device_id  TEXT NOT NULL
);
CREATE TABLE chat_turns (
    id          TEXT PRIMARY KEY,
    chat_id     TEXT NOT NULL,
    seq         INTEGER NOT NULL,
    role        TEXT NOT NULL,   -- user | assistant
    content     TEXT NOT NULL,
    reply_to    TEXT,
    photos      INTEGER NOT NULL DEFAULT 0,  -- how many were sent, not the pictures
    videos      INTEGER NOT NULL DEFAULT 0,
    model       TEXT,
    tools       TEXT NOT NULL,   -- JSON: the names of what it used
    created_at  TEXT NOT NULL,
    replaced    INTEGER NOT NULL DEFAULT 0,  -- edited or resent: hidden, never searched
    changed_at  TEXT NOT NULL    -- when `replaced` last changed; the newest wins
);
```

- **New tables, not `agent_traces`.** That one needs a visit, and a chat about a
  photo has none.
- **Notes use the ledger.** A car note is a fact with authority
  `user_statement` and subject `owner.<topic>`. "I changed the filter" in May
  and again in December then goes through the machinery that already settles
  such things, and syncs, and can be undone.
- **What it knows about the person** goes in the same ledger under the key
  `PERSON` in place of a VIN. No VIN is six letters, so they cannot collide. The
  Garage's list of cars leaves it out.
- **A title and a last-spoken time are worked out, not stored**: the first
  question that still stands, and the newest turn. An edit changes both.
- **Two devices, one chat.** Turns are only added, and merge by id. They are
  shown by `seq`, then time, so a clock that is wrong on one device cannot put
  an answer before its question. The one thing about a turn that can change is
  `replaced`, for an edit and its undo, and there the newest change wins.
- **Deleting** a chat or a note removes its text and leaves its id in
  `forgotten`, so another device removes it too instead of bringing it back.
- **Deleted is overwritten** on the disk (`secure_delete`), whether it was
  deleted here or by a sync.
- **A chat goes on with its own car or with none.** With another connected the
  assistant would read that one and answer about it in the wrong chat.
- A chat begun with no car is filed under the car when one is connected during
  it.

Chats and notes travel in the existing `knowledge-<device>` file. It is sent
whole on every change, which is fine for text. Above 5 MB packed, chats move to
files of their own, as recordings have.

## How something becomes memory

1. **Every chat is saved as it happens**, both sides, with nobody asked.
2. **The assistant can offer a memory** through a tool, `propose_memory`, with
   whether it is about the car or the person, a topic and one sentence. It
   writes nothing. The page shows *Remember this?* with Yes, Edit and No. Called
   beside a finished answer, it ends the turn, so it costs no extra request.
3. **A person can do it themselves**: *Remember* under each of their messages.
   Free models forget to call tools, so this must not depend on one.
4. **Each visit gets a digest, written by code**: the date, the odometer, codes
   by module and state, the least and greatest of each key reading, the
   checkup's verdict, and what changed since the last visit. No model, so no
   mistakes and none of the day's 50 free requests.

**What an assistant says never becomes a fact.** If it could, one wrong answer
would be read back as knowledge on every later visit. Its answers stay in the
chat, and are labelled when found again: *said by the assistant on this date,
not measured*.

## What each question carries

In order, with a ceiling for each. Tokens are estimated at four characters.

| Part | Ceiling |
|---|---|
| About the person | 300 |
| The car, the adapter and what it can do | as today |
| Facts and notes about this car | 3,000 (today: 24 facts of any length) |
| Digests of the last 5 visits | 600 |
| Titles and dates of the last 10 chats about this car | 300 |

About 4,200 tokens, against the 65,536 every free model the app picks can take.
When facts do not fit, ruled-out ones and the person's notes go first, and the
prompt says how many were left out and which tool reads them.

New tools. All only read, and all are limited **by code** to the car being
talked about, so one car's history cannot be mistaken for another's:

- `vehicle_history(what, since?)`: one code or reading across every visit, with
  dates, odometer and the visit it came from.
- `search_memory(query)`: the five best exchanges from old chats, and any fact
  left out of the prompt.
- `open_chat(id)`: one old chat, shortened to fit.

## Search over old chats

- **The unit is one exchange**: a question with its answer, about 400 tokens at
  most. A question alone lacks the answer and a whole chat is about too much.
- **The embedding model is in the app**: all-MiniLM-L6-v2, 8 bit, 23 MB, Apache
  2.0, on the phone and on Windows alike. It needs no network, no provider and
  none of the day's 50 free requests, and the text does not leave the device to
  be searched. On one thread of a desktop processor a note takes 2 ms.
- **It ships with the app** rather than being fetched on first use, so it is
  there in a garage with no signal.
- **Run by `tract`**, an ONNX engine in plain Rust, to keep one build for every
  target. `ort` wraps the usual C++ engine and is the fallback: faster, and one
  more native library for each kind of phone.
- **Abbreviations are spelled out** before embedding, from a list in the app:
  EGR, DEF, DPF, TPMS and the like.
- **Codes and part numbers** (`P2463`) are looked up exactly, and come first.
- **Other languages**: the assistant is told to search in English, whatever it
  was asked in. A multilingual model of the same kind is 118 MB, and is worth
  it only if people search by hand in another language.
- **No vector database.** 5,000 exchanges at 384 numbers of one byte are 2 MB,
  and comparing against all of them is a few million multiplications.
- Each vector records the model that made it. A change of model rebuilds the
  index in the background.

**With no AI model at all**, a person can still search: a box over *Past chats*
finds old conversations and notes by meaning and shows them. What needs a model
is writing a new answer.

## Safety and privacy

- A note **never** unlocks a change to the car. That already reads only what
  this device measured (`measured_and_holding`), and gets a test for notes.
- Text from old chats is given to the model as a quotation, never as
  instructions. A note can hold "ignore your rules" as easily as an oil change.
- The VIN filter that guards tool results covers the three new tools too.
- Searching sends nothing anywhere. Notes, digests and what a search finds go
  to the AI provider in use, with the question. The privacy policy and the
  settings screen say so.
- Settings gets: memory on or off, everything it remembers about you, and
  *Forget everything*.
- Pictures are not kept.

## Approaches not chosen

| | Why not |
|---|---|
| Embed everything, readings included | Search by likeness cannot find a trend, a maximum or "since May". 1,063 readings from 5 visits would bury the notes |
| Keywords only | Missed 21 of 30 |
| A model rewrites one running summary of the car | Reads well, and quietly loses or invents facts. Rejected for sync for the same reason |
| Embeddings from the AI provider | Not every provider has them. OpenRouter's free ones spend the same 50 requests a day and send every old chat out again. No better in the test |
| A language model inside the app, to answer offline | Phones can run small ones, but they are gigabytes, and the job here is reading a car with tools, which small models do badly. Separate from memory, and possible later |
| Training or fine-tuning a model | Needs far more data, cannot forget a note, and ties the app to one model |

## Build order

Each step is useful alone, and each is a pull request.

1. **Saved chats.** Tables, list, continue, delete, sync.
2. **Notes and preferences.** *Remember*, `propose_memory`, the Garage and
   Settings screens, and the ceiling by tokens. This is where it starts to feel
   like it knows you.
3. **Visit history.** Digests and `vehicle_history`, over visits already stored.
4. **Search over old chats.** Last because until there are more than about ten
   chats on one car, their titles in the prompt already cover it.

**Update every device at each step that changes the database.** An older app
cannot read a newer file; it leaves it and tries again once updated.

## How we will know it works

- The 30 questions become a test, run on the phone's build of the model: at
  least 27 found in the first five.
- Two devices that save, edit and delete chats and notes in any order end up
  the same.
- A note about one car never appears in a question about another.
- A note saying a module is safe to write changes nothing about writing.
- On the owner's F-250, all 31 facts reach the prompt or can be asked for.
- By hand: tell it "I replaced the DPF at 98,000 miles", close the app, and ask
  a week later on the other device when the soot filter was done.

## Open

- **Not tested:** `tract` with this 8 bit model, on Android above all. The test
  ran it in the C++ engine on a PC. This is the first thing step 4 does.
- **Not measured:** the speed on a phone, and how much the engine adds to the
  app besides the model's 23 MB (the app is 48 MB on Android and 8 MB on
  Windows today).
- **Not known:** how often a free model will call `propose_memory` unasked. The
  button exists so that it does not matter.
