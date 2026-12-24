# Photos and short videos in Ask

Asked for on 2026-12-23: "there is no option to either take a picture or small
video and send it into the chat with the AI mechanic". Approved the same day,
photos and video together.

## Why

A leak, a worn belt, a dash light or a cracked hose is not on the bus. The
person can see it and the assistant could not.

## What it does

- A camera button by the message box. On a phone: take a photo, record a short
  video, or choose from the phone. On a computer: choose a file.
- Up to 4 photos, or one video, per message. Each is shown before it is sent and
  can be removed. A message may be a picture with no words.
- It works with no vehicle connected. Asking without a picture still needs one.
- A video goes as 8 stills spread over its first 15 seconds. **No sound is
  sent**, and the assistant is told so.
- The assistant says what it sees as its opinion. A picture is never a reading,
  never evidence, and nothing about it is recorded.

## Approaches

| | For | Against |
|---|---|---|
| **Stills made in the page (chosen)** | every model that sees pictures can use it; small; no new dependency | no sound, and motion only as a sequence |
| Send the video file | motion and, for a few models, sound | few models take it, each in its own way; tens of megabytes from a driveway |
| Make the stills in the core | one place for all clients | needs a video decoder in the Android build |

## Rules the code keeps

1. **Location is removed twice.** The page redraws every picture, which drops
   its metadata. The core also removes it from what it is handed, because that
   promise must not depend on which client sent the picture.
2. **A model that cannot see is never handed a picture quietly.** If the new
   message has a picture, the turn stops and says so. If only older messages
   do, they are replaced by a note and the turn goes on.
   - OpenRouter: its model list says which accept images. `auto:free` picks
     only from those for a turn with pictures.
   - Ollama: `/api/show` lists `vision`.
   - Installed agent CLIs: text only, so no.
   - Anthropic: yes. Other endpoints: not known, so it is sent, and a refusal
     about images is reported as this rather than as a raw error.
3. **At most 8 pictures go to a model**, newest messages first, whole messages
   at a time. Older ones become a note.
4. Pictures live in the open conversation only. They are not in the session
   database, a transcript, a report, or device sync.
5. The first time, the page says where the picture is going and to leave plates
   and faces out.

## Android

The WebView hands a camera request to the camera app and falls back to the file
picker when it cannot. Two things made it always fall back: the manifest did not
declare that the app looks for a camera (Android 11 hides other apps), and the
file provider did not cover the folder the photo is written to. The CAMERA
permission stays undeclared: the camera app takes the picture, not this one.
Photos taken this way are left in the app's own folder, so they are deleted the
next time the app starts.

## Not included

Sound, live camera, drawing on a picture, and keeping pictures with a visit.
