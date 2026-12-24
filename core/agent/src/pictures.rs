//! Pictures a person attaches to a question.
//!
//! A leak or a dash light is not on the bus, so a person can show the
//! assistant one. A picture is something a person sent, never something the
//! vehicle reported: nothing here records one, and none of it is evidence.
//!
//! Three promises are kept here rather than in the interface, because they must
//! not depend on which client sent the picture: where it was taken is removed,
//! a model that cannot see is never handed one quietly, and only a few go at
//! once.

use crate::provider::{ChatRequest, Content, LlmProvider, Message, Role};
use crate::AgentError;
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use std::fmt;

/// The most pictures that go to a model in one turn, and so the most one
/// message may carry. A video is this many stills.
pub const MAX_PICTURES: usize = 8;

/// The largest picture accepted, decoded. The interface sends well under this.
pub const MAX_PICTURE_BYTES: usize = 2 * 1024 * 1024;

/// What replaces a picture that is not being sent any more.
const GONE: &str =
    "[What was attached here is no longer attached, so you cannot look at it again.]";

/// One JPEG, with everything but the image itself taken out.
///
/// Only [`Picture::from_base64`] makes one, so having a `Picture` means its
/// metadata has been removed.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Picture {
    data: String,
}

impl fmt::Debug for Picture {
    /// Its size, never its contents: requests are logged when debugging.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Picture({} base64 characters)", self.data.len())
    }
}

impl Picture {
    /// Every picture is one of these.
    pub const MEDIA_TYPE: &'static str = "image/jpeg";

    /// Read a base64 JPEG and strip its metadata. The error is for a person.
    pub fn from_base64(data: &str) -> Result<Self, String> {
        // Checked before decoding, so an enormous one is never expanded.
        if data.len() / 4 * 3 > MAX_PICTURE_BYTES + 3 {
            return Err("the picture is too large".into());
        }
        let bytes = STANDARD.decode(data).map_err(|_| "the picture could not be read")?;
        let clean = without_metadata(&bytes).ok_or("the picture is not a complete JPEG")?;
        Ok(Picture { data: STANDARD.encode(clean) })
    }

    /// The JPEG, base64 encoded.
    pub fn base64(&self) -> &str {
        &self.data
    }

    /// The JPEG as a `data:` URL.
    pub fn data_url(&self) -> String {
        format!("data:{};base64,{}", Self::MEDIA_TYPE, self.data)
    }
}

/// `jpeg` with only what is needed to draw it.
///
/// Cameras write where and when a picture was taken, and on what, into
/// application segments, and some append a second image or a video after the
/// end. Everything is dropped except the segments that change how the pixels
/// are drawn. `None` when it is not a complete JPEG.
fn without_metadata(jpeg: &[u8]) -> Option<Vec<u8>> {
    if !jpeg.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut out = vec![0xFF, 0xD8];
    let mut at = 2;
    loop {
        if *jpeg.get(at)? != 0xFF {
            return None;
        }
        // Any number of fill bytes may come before a marker.
        while *jpeg.get(at + 1)? == 0xFF {
            at += 1;
        }
        let marker = jpeg[at + 1];
        if marker == 0xD9 {
            out.extend([0xFF, 0xD9]);
            return Some(out);
        }
        let length = usize::from(u16::from_be_bytes([*jpeg.get(at + 2)?, *jpeg.get(at + 3)?]));
        let end = at + 2 + length;
        let body = jpeg.get(at + 4..end)?;
        let keep = match marker {
            0xE0 => true,
            0xE2 => body.starts_with(b"ICC_PROFILE\0"),
            0xEE => body.starts_with(b"Adobe"),
            0xE1..=0xEF | 0xFE => false,
            _ => true,
        };
        if keep {
            out.extend(&jpeg[at..end]);
        }
        at = end;
        // A scan is followed by its compressed data, which runs to the next
        // marker that is neither a stuffed zero nor a restart.
        if marker == 0xDA {
            let start = at;
            while !(*jpeg.get(at)? == 0xFF && !matches!(*jpeg.get(at + 1)?, 0x00 | 0xD0..=0xD7)) {
                at += 1;
            }
            out.extend(&jpeg[start..at]);
        }
    }
}

/// What a person attached to one message.
#[derive(Debug, Clone, PartialEq)]
pub enum Attachment {
    /// One photo.
    Photo(Picture),
    /// A short video, as stills in the order they were filmed.
    Video {
        /// How much of the video the stills cover.
        seconds: f32,
        /// The stills, evenly spaced.
        stills: Vec<Picture>,
    },
}

/// A user message carrying `text` and what came with it.
///
/// Each attachment is introduced in words. A model shown eight pictures with
/// nothing said takes them for eight things, and one shown stills from a video
/// has to be told there was no sound, or it will describe the noise.
pub fn user_message(text: &str, attachments: Vec<Attachment>) -> Message {
    let mut content = Vec::new();
    if !text.trim().is_empty() || attachments.is_empty() {
        content.push(Content::text(text));
    }
    for a in attachments {
        match a {
            Attachment::Photo(p) => {
                content.push(Content::text("[The person attached this photo.]"));
                content.push(Content::Image(p));
            }
            Attachment::Video { seconds, stills } => {
                content.push(Content::text(format!(
                    "[The person attached a video. These are {} stills from {seconds:.0} seconds \
                     of it, in order and evenly spaced. You have no sound from it.]",
                    stills.len()
                )));
                content.extend(stills.into_iter().map(Content::Image));
            }
        }
    }
    Message { role: Role::User, content }
}

/// Whether a model can look at a picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sight {
    /// It can.
    Yes,
    /// It cannot.
    No,
    /// Nothing says. It is sent, and a refusal is explained.
    Unknown,
}

/// The pictures in `messages`, oldest first.
pub fn all(messages: &[Message]) -> Vec<Picture> {
    messages.iter().flat_map(|m| pictures_in(m).cloned()).collect()
}

fn pictures_in(m: &Message) -> impl Iterator<Item = &Picture> {
    m.content.iter().filter_map(|c| match c {
        Content::Image(p) => Some(p),
        _ => None,
    })
}

/// Take the pictures out of a message and say once that they were there.
fn put_away(m: &mut Message) {
    let before = m.content.len();
    m.content.retain(|c| !matches!(c, Content::Image(_)));
    if m.content.len() != before {
        m.content.push(Content::text(GONE));
    }
}

/// `history` with only the pictures `provider` should be sent.
///
/// Newest messages first, and a message's pictures go together or not at all:
/// half a video answers a question nobody asked. A model that cannot see is
/// an error when the question being asked now has a picture, and otherwise the
/// older pictures are put away and the conversation carries on.
pub async fn fit(
    provider: &dyn LlmProvider,
    mut history: Vec<Message>,
) -> Result<Vec<Message>, AgentError> {
    let mut left = Some(MAX_PICTURES);
    for m in history.iter_mut().rev() {
        let n = pictures_in(m).count();
        if n == 0 {
            continue;
        }
        left = left.and_then(|l| l.checked_sub(n));
        if left.is_none() {
            put_away(m);
        }
    }
    if all(&history).is_empty() || provider.sees_pictures().await != Sight::No {
        return Ok(history);
    }
    if history.last().is_some_and(|m| pictures_in(m).next().is_some()) {
        return Err(cannot_see(provider));
    }
    history.iter_mut().for_each(put_away);
    Ok(history)
}

fn cannot_see(provider: &dyn LlmProvider) -> AgentError {
    let detail = if provider.model() == crate::provider::openrouter::AUTO_FREE {
        "none of the free models that can see pictures is available right now. Try again later, \
         or pick a specific model in Settings."
            .to_string()
    } else {
        format!(
            "the model in use, {}, cannot see pictures. Pick one that can in Settings, or ask \
             again without the picture.",
            provider.model()
        )
    };
    AgentError::CannotSeePictures { provider: provider.label().to_string(), detail }
}

/// `e`, said as "this model cannot see" when that is what it means.
///
/// For the endpoints whose [`Sight`] is unknown until one is asked.
pub fn explain(e: AgentError, provider: &dyn LlmProvider, request: &ChatRequest) -> AgentError {
    let AgentError::Api { status, message, .. } = &e else { return e };
    let said = message.to_ascii_lowercase();
    let about_pictures = said.contains("multimodal")
        || (["image", "vision"].iter().any(|w| said.contains(w)) && said.contains("support"));
    if (400..=501).contains(status) && about_pictures && !all(&request.messages).is_empty() {
        return cannot_see(provider);
    }
    e
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::{ChatResponse, ProviderInfo};

    fn segment(marker: u8, body: &[u8]) -> Vec<u8> {
        let mut s = vec![0xFF, marker];
        s.extend(((body.len() + 2) as u16).to_be_bytes());
        s.extend(body);
        s
    }

    /// The shape of a phone's JPEG: two scans, the second with a restart and a
    /// stuffed zero in it, and a video appended after the end.
    fn from_a_camera() -> Vec<u8> {
        [
            vec![0xFF, 0xD8],
            segment(0xE0, b"JFIF\0"),
            segment(0xE1, b"Exif\0\0GPS 33.4484 N"),
            segment(0xE1, b"http://ns.adobe.com/xap/1.0/\0GPSLatitude"),
            segment(0xE2, b"ICC_PROFILE\0colour"),
            segment(0xE2, b"MPF\0second image"),
            segment(0xED, b"Photoshop caption"),
            segment(0xEE, b"Adobe\0d"),
            segment(0xFE, b"a comment"),
            segment(0xDB, &[1, 2, 3]),
            segment(0xDA, &[9]),
            vec![0x11, 0xFF, 0x00, 0x22],
            segment(0xC4, &[4, 5]),
            segment(0xDA, &[8]),
            vec![0x33, 0xFF, 0xD0, 0x44],
            vec![0xFF, 0xD9],
            b"ftypmp42 GPS again".to_vec(),
        ]
        .concat()
    }

    fn picture() -> Picture {
        Picture::from_base64(&STANDARD.encode(from_a_camera())).unwrap()
    }

    #[test]
    fn where_it_was_taken_is_removed_and_the_image_is_not() {
        let kept = STANDARD.decode(picture().base64()).unwrap();
        let expected = [
            vec![0xFF, 0xD8],
            segment(0xE0, b"JFIF\0"),
            segment(0xE2, b"ICC_PROFILE\0colour"),
            segment(0xEE, b"Adobe\0d"),
            segment(0xDB, &[1, 2, 3]),
            segment(0xDA, &[9]),
            vec![0x11, 0xFF, 0x00, 0x22],
            segment(0xC4, &[4, 5]),
            segment(0xDA, &[8]),
            vec![0x33, 0xFF, 0xD0, 0x44],
            vec![0xFF, 0xD9],
        ]
        .concat();
        assert_eq!(kept, expected);
    }

    /// Cut anywhere, it is refused rather than read past its end.
    #[test]
    fn a_broken_picture_is_refused_at_every_length() {
        let whole = from_a_camera();
        let end = whole.windows(2).position(|w| w == [0xFF, 0xD9]).unwrap() + 2;
        for n in 0..end {
            assert!(Picture::from_base64(&STANDARD.encode(&whole[..n])).is_err(), "{n} bytes");
        }
        assert!(Picture::from_base64(&STANDARD.encode(&whole[..end])).is_ok());
        assert!(Picture::from_base64("not base64!").is_err());
        assert!(Picture::from_base64(&STANDARD.encode(b"\x89PNG\r\n\x1a\n")).is_err());
        let huge = "A".repeat(MAX_PICTURE_BYTES * 2);
        assert_eq!(Picture::from_base64(&huge).unwrap_err(), "the picture is too large");
    }

    #[test]
    fn a_picture_is_never_printed() {
        let shown = format!("{:?}", user_message("look", vec![Attachment::Photo(picture())]));
        assert!(!shown.contains(picture().base64()), "{shown}");
    }

    #[test]
    fn a_video_says_how_long_it_is_and_that_there_is_no_sound() {
        let video = Attachment::Video { seconds: 14.6, stills: vec![picture(), picture()] };
        let m = user_message("", vec![video]);
        assert!(m.text().contains("2 stills from 15 seconds"), "{}", m.text());
        assert!(m.text().contains("no sound"), "{}", m.text());
        assert_eq!(m.content.len(), 3, "no empty text block: some providers refuse one");
    }

    struct Eyes(Sight);

    #[async_trait::async_trait]
    impl LlmProvider for Eyes {
        fn id(&self) -> &str {
            "eyes"
        }
        fn label(&self) -> &str {
            "Workshop"
        }
        fn model(&self) -> &str {
            "some-model"
        }
        async fn chat(&self, _: &ChatRequest) -> Result<ChatResponse, AgentError> {
            unreachable!("fit asks nothing of the model")
        }
        async fn probe(&self) -> Result<ProviderInfo, AgentError> {
            unreachable!("fit does not probe")
        }
        async fn sees_pictures(&self) -> Sight {
            self.0
        }
    }

    fn photos(n: usize) -> Message {
        user_message("look", (0..n).map(|_| Attachment::Photo(picture())).collect())
    }

    #[tokio::test]
    async fn the_newest_pictures_go_and_a_message_is_never_split() {
        let history = vec![photos(1), photos(5), Message::assistant("a hose"), photos(4)];
        let kept = fit(&Eyes(Sight::Yes), history).await.unwrap();
        let counts: Vec<usize> = kept.iter().map(|m| pictures_in(m).count()).collect();
        // Five would make nine, so they wait; the one older still does not
        // jump the queue past them.
        assert_eq!(counts, [0, 0, 0, 4]);
        assert!(kept[0].text().contains("no longer attached"));
        assert!(!kept[3].text().contains("no longer attached"));
    }

    #[tokio::test]
    async fn a_model_that_cannot_see_is_never_handed_one_quietly() {
        let e = fit(&Eyes(Sight::No), vec![photos(1)]).await.unwrap_err();
        assert_eq!(e.code(), "model_cannot_see");
        assert!(e.to_string().contains("some-model"), "{e}");

        // An older picture does not stop a question that has none.
        let asked = vec![photos(1), Message::assistant("a hose"), Message::user("which one?")];
        let kept = fit(&Eyes(Sight::No), asked).await.unwrap();
        assert!(all(&kept).is_empty());
        assert!(kept[0].text().contains("no longer attached"));

        assert_eq!(all(&fit(&Eyes(Sight::Unknown), vec![photos(2)]).await.unwrap()).len(), 2);
    }

    #[test]
    fn a_refusal_about_pictures_is_said_in_words() {
        let eyes = Eyes(Sight::Unknown);
        let api = |message: &str| AgentError::Api {
            provider: "Workshop".into(),
            status: 404,
            message: message.into(),
        };
        let request = |m: Message| ChatRequest {
            system: String::new(),
            messages: vec![m],
            tools: vec![],
            max_tokens: 1,
        };
        for said in [
            "No endpoints found that support image input",
            "some-model is not a multimodal model",
            "This model does not support vision",
        ] {
            assert_eq!(explain(api(said), &eyes, &request(photos(1))).code(), "model_cannot_see");
        }
        // Anything else, or a turn with no picture, keeps its own error.
        let other = explain(api("model not found"), &eyes, &request(photos(1)));
        assert_eq!(other.code(), "provider_error");
        let no_picture = explain(
            api("No endpoints found that support image input"),
            &eyes,
            &request(Message::user("hi")),
        );
        assert_eq!(no_picture.code(), "provider_error");
    }
}
