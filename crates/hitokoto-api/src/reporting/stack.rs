//! Capture bounded, unresolved native PCs at the fault. Only the reporter
//! enumerates images. Never send the loader's paths, names or unrelated modules.
use std::sync::LazyLock;

use sentry::integrations::backtrace::{Frame, Stacktrace};
use sentry::integrations::debug_images::debug_images;
use sentry::protocol::{DebugImage, Event, SymbolicDebugImage};

const DEPTH: usize = 64;
const EXECUTABLE: &str = env!("CARGO_PKG_NAME");

fn contains(image: &SymbolicDebugImage, address: u64) -> bool {
    address
        .checked_sub(image.image_addr.0)
        .is_some_and(|offset| offset < image.image_size)
}

// Identify our executable by code address, even when the operator renames it.
fn executable() -> Option<SymbolicDebugImage> {
    let pc = executable as *const () as usize as u64;
    debug_images().into_iter().find_map(|image| {
        let DebugImage::Symbolic(mut image) = image else {
            return None;
        };
        if !contains(&image, pc) || image.id.is_nil() {
            return None;
        }
        image.name = format!("{EXECUTABLE}{}", std::env::consts::EXE_SUFFIX);
        image.debug_file = cfg!(windows).then(|| format!("{EXECUTABLE}.pdb"));
        Some(image)
    })
}

static IMAGE: LazyLock<Option<SymbolicDebugImage>> = LazyLock::new(executable);

#[derive(Clone, Debug, Default)]
pub struct Stack(Box<[u64]>);

impl Stack {
    pub(crate) fn if_enabled() -> Self {
        if super::enabled() {
            Self::capture()
        } else {
            Self::default()
        }
    }

    pub(crate) fn capture() -> Self {
        let mut pcs = Vec::with_capacity(DEPTH);
        backtrace::trace(|frame| {
            pcs.push(frame.ip() as usize as u64);
            pcs.len() < DEPTH
        });
        Self(pcs.into_boxed_slice())
    }

    pub(super) fn attach(&self, event: &mut Event<'_>) -> Option<Stacktrace> {
        let image = IMAGE.as_ref()?;
        let frames = self
            .0
            .iter()
            .copied()
            .filter(|&pc| contains(image, pc))
            .map(|pc| Frame {
                instruction_addr: Some(pc.into()),
                ..Frame::default()
            })
            .collect();
        let trace = Stacktrace::from_frames_reversed(frames)?;
        event.debug_meta.to_mut().images.push(image.clone().into());
        Some(trace)
    }
}

impl snafu::GenerateImplicitData for Stack {
    fn generate() -> Self {
        Self::if_enabled()
    }
}

#[cfg(test)]
mod tests {
    use sentry::protocol::Event;

    use super::{DEPTH, Stack};

    #[test]
    fn capture_is_bounded_and_unmapped_addresses_never_leave_the_process() {
        let captured = Stack::capture();
        assert!((1..=DEPTH).contains(&captured.0.len()));
        for stack in [Stack::default(), Stack(Box::new([0, u64::MAX]))] {
            let mut event = Event::default();
            assert!(stack.attach(&mut event).is_none());
            assert!(event.debug_meta.is_empty());
        }
    }
}
