// Turning what a camera saved into what a model can look at.
//
// Everything is redrawn on a canvas and saved again as a JPEG. That makes it
// small enough to send from a driveway, turns it the right way up, and leaves
// behind everything the camera wrote beside the image, including where it was
// taken. The core removes that again, so the promise holds for any client.

/** One photo or one video, ready to send. Pictures are JPEG `data:` URLs. */
export type Attachment =
  | { id: number; kind: "photo"; picture: string }
  | { id: number; kind: "video"; stills: string[]; seconds: number; fullSeconds: number };

export const MAX_PHOTOS = 4;
/** A video's stills, and the most pictures the core sends to a model at once. */
export const MAX_PICTURES = 8;
export const MAX_SECONDS = 15;

/** Enough to read a part number; more is only shrunk again by the model. */
const PHOTO_EDGE = 1568;
const STILL_EDGE = 1024;
/** How long to wait for a video to do anything before giving up on it. */
const PATIENCE_MS = 10_000;

let lastId = 0;

export const picturesOf = (a: Attachment) => (a.kind === "photo" ? [a.picture] : a.stills);

function redraw(source: CanvasImageSource, width: number, height: number, edge: number): string {
  const scale = Math.min(1, edge / Math.max(width, height));
  const canvas = document.createElement("canvas");
  canvas.width = Math.max(1, Math.round(width * scale));
  canvas.height = Math.max(1, Math.round(height * scale));
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("This device could not prepare the picture.");
  ctx.imageSmoothingQuality = "high";
  ctx.drawImage(source, 0, 0, canvas.width, canvas.height);
  return canvas.toDataURL("image/jpeg", 0.85);
}

async function readPhoto(file: File): Promise<Attachment> {
  let image: ImageBitmap;
  try {
    image = await createImageBitmap(file);
  } catch {
    throw new Error("That photo is in a format this app cannot open. Take it with the camera button instead.");
  }
  try {
    return { id: ++lastId, kind: "photo", picture: redraw(image, image.width, image.height, PHOTO_EDGE) };
  } finally {
    image.close();
  }
}

/** Resolve on `event`, or fail if the video errors or goes quiet. */
function once(video: HTMLVideoElement, event: string, start?: () => void): Promise<void> {
  return new Promise((resolve, reject) => {
    const done = (then: () => void) => () => {
      clearTimeout(timer);
      video.removeEventListener(event, ok);
      video.removeEventListener("error", bad);
      then();
    };
    const ok = done(resolve);
    const bad = done(() => reject(new Error("unreadable")));
    const timer = setTimeout(bad, PATIENCE_MS);
    video.addEventListener(event, ok);
    video.addEventListener("error", bad);
    start?.();
  });
}

async function readVideo(file: File): Promise<Attachment> {
  const url = URL.createObjectURL(file);
  const video = document.createElement("video");
  video.muted = true;
  video.playsInline = true;
  video.preload = "auto";
  try {
    await once(video, "loadeddata", () => { video.src = url; });
    // Some recorders leave the length out. Seeking past the end finds it.
    if (!Number.isFinite(video.duration)) {
      await once(video, "seeked", () => { video.currentTime = 1e7; });
    }
    const full = Number.isFinite(video.duration) ? video.duration : video.currentTime;
    if (!(full > 0) || !video.videoWidth) throw new Error("unreadable");
    const seconds = Math.min(full, MAX_SECONDS);
    const stills: string[] = [];
    for (let i = 0; i < MAX_PICTURES; i++) {
      // The middle of each eighth: the very first and last moments are
      // mostly the phone being raised and lowered.
      const at = (seconds * (i + 0.5)) / MAX_PICTURES;
      await once(video, "seeked", () => { video.currentTime = at; });
      stills.push(redraw(video, video.videoWidth, video.videoHeight, STILL_EDGE));
    }
    return { id: ++lastId, kind: "video", stills, seconds, fullSeconds: full };
  } catch {
    throw new Error("That video could not be opened here. Try a shorter one, or take a photo instead.");
  } finally {
    video.removeAttribute("src");
    video.load();
    URL.revokeObjectURL(url);
  }
}

/**
 * Add what was picked to what is already attached: up to four photos, or one
 * video. `problem` says what was left out, in words for a person.
 */
export async function attach(
  current: Attachment[],
  files: File[],
): Promise<{ attachments: Attachment[]; problem: string | null }> {
  const video = files.find((f) => f.type.startsWith("video/"));
  if (video) {
    const others = files.length > 1 || current.length > 0;
    return {
      attachments: [await readVideo(video)],
      problem: others ? "A video goes by itself, so only the video is attached." : null,
    };
  }
  const photos: Attachment[] = current.filter((a) => a.kind === "photo");
  const room = MAX_PHOTOS - photos.length;
  // One at a time: four full-size photos decoded together is a lot of memory
  // for a phone that is also holding the adapter's connection.
  for (const f of files.slice(0, room)) photos.push(await readPhoto(f));
  let problem: string | null = null;
  if (files.length > room) problem = `Up to ${MAX_PHOTOS} photos fit in one message, so the rest were left out.`;
  else if (current.some((a) => a.kind === "video")) problem = "The photo replaced the video. Only one kind fits in a message.";
  return { attachments: photos, problem };
}

/** What the core is sent for one attachment. */
export function toWire(a: Attachment) {
  const bare = (url: string) => url.slice(url.indexOf(",") + 1);
  return a.kind === "photo"
    ? { kind: "photo" as const, data: bare(a.picture) }
    : { kind: "video" as const, seconds: a.seconds, stills: a.stills.map(bare) };
}
