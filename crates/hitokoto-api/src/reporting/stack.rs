//! Copy only allowlisted application boundaries. A thread never owns a
//! future's context between polls, even when a task migrates or unwinds.
use std::cell::Cell;
use std::future::{Future, poll_fn};
use std::panic::Location;
use std::pin::pin;

use sentry::protocol::{Frame, Stacktrace};

const DEPTH: usize = 8;

macro_rules! files {
    ($($id:ident => $path:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum File { $($id),+ }

        impl File {
            fn path(self) -> &'static str {
                match self { $(Self::$id => $path),+ }
            }

            fn parse(path: &str) -> Option<Self> {
                let normalize = |b| if b == b'\\' { b'/' } else { b };
                for root in ["crates/hitokoto-api/src/", concat!(env!("CARGO_MANIFEST_DIR"), "/src/")] {
                    let Some((prefix, rest)) = path.split_at_checked(root.len()) else {continue};
                    if prefix.bytes().map(normalize).eq(root.bytes().map(normalize)) {
                        return [$(Self::$id),+].into_iter().find(|f| rest.bytes().map(normalize).eq(f.path().bytes()));
                    }
                }
                None
            }
        }
    };
}

files! {
    Bootstrap => "bootstrap.rs", Logging => "logging.rs", Index => "index.rs",
    Bundle => "sentence_bundle.rs", Directory => "directory.rs",
    Middleware => "http/middleware.rs", Sentence => "http/sentence.rs",
    Status => "http/status.rs", Ping => "http/ping.rs", Debug => "http/debug.rs",
    Favicon => "http/favicon.rs", Query => "http/query.rs", Response => "http/response.rs",
    Error => "http/error.rs", Routes => "http/routes.rs",
    Accounting => "requests/service.rs", Model => "requests/model.rs",
    Window => "requests/window.rs", Observation => "requests/observation.rs",
    Sync => "snapshot/service.rs", Disk => "snapshot/disk.rs", Mirror => "snapshot/mirror.rs",
    Reader => "snapshot/reader.rs", Storage => "storage/db.rs", Migration => "storage/migration.rs",
    Banner => "banner/welcome.rs", Render => "banner/render.rs",
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Site {
    Run,
    Bind,
    Serve,
    Sync,
    Writer,
    Sampler,
    Persist,
    Count,
    Sentence,
    Status,
    Ping,
    Debug,
    Favicon,
    Serialize,
}

impl Site {
    fn name(self) -> &'static str {
        match self {
            Self::Run => "bootstrap::run",
            Self::Bind => "bootstrap::App::bind",
            Self::Serve => "bootstrap::App::serve",
            Self::Sync => "snapshot::SyncService::run",
            Self::Sampler => "http::status::Sampler::run",
            Self::Writer => "requests::Service::run",
            Self::Persist => "requests::service::persist",
            Self::Count => "http::middleware::count",
            Self::Sentence => "http::sentence::sentence",
            Self::Status => "http::status::status",
            Self::Ping => "http::ping::ping",
            Self::Debug => "http::debug::test",
            Self::Favicon => "http::favicon",
            Self::Serialize => "http::response::JsonResponse::into_response",
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Entry {
    file: File,
    function: Option<Site>,
    line: u32,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Stack {
    frames: [Option<Entry>; DEPTH],
}

thread_local! {
    static CURRENT: Cell<Stack> = const { Cell::new(Stack { frames: [None; DEPTH] }) };
}

pub(crate) struct Guard(Stack);
impl Drop for Guard {
    fn drop(&mut self) {
        let _ = CURRENT.try_with(|slot| slot.set(self.0));
    }
}

impl Stack {
    pub(crate) fn current() -> Self {
        CURRENT.try_with(Cell::get).unwrap_or_default()
    }

    fn install(self) -> Guard {
        Guard(CURRENT.with(|slot| slot.replace(self)))
    }

    fn push(&mut self, entry: Entry) {
        self.frames.rotate_left(1);
        self.frames[DEPTH - 1] = Some(entry);
    }

    #[track_caller]
    pub(crate) fn at(site: Site) -> Self {
        Self::current().with_site(site)
    }

    #[track_caller]
    pub(crate) fn with_site(mut self, site: Site) -> Self {
        let loc = Location::caller();
        if let Some(file) = File::parse(loc.file()) {
            self.push(Entry {
                file,
                function: Some(site),
                line: loc.line(),
            });
        }
        self
    }

    pub(super) fn panic(&mut self, location: Option<&Location<'_>>) -> (super::PanicSite, bool) {
        let Some((file, line)) =
            location.and_then(|loc| Some((File::parse(loc.file())?, loc.line())))
        else {
            return (super::PanicSite::Unknown, false);
        };
        let code = match file {
            File::Sentence => super::PanicSite::Sentence,
            File::Middleware => super::PanicSite::Middleware,
            File::Accounting | File::Storage => super::PanicSite::Statistics,
            File::Sync | File::Disk | File::Mirror | File::Bundle => super::PanicSite::Bundle,
            File::Bootstrap => super::PanicSite::Bootstrap,
            _ => super::PanicSite::Unknown,
        };
        if let Some(last) = &mut self.frames[DEPTH - 1]
            && last.file == file
            && (last.line == line
                || matches!(
                    last.function,
                    Some(Site::Sentence | Site::Ping | Site::Debug | Site::Favicon)
                ))
        {
            last.line = line;
        } else {
            self.push(Entry {
                file,
                line,
                function: None,
            });
        }
        (code, true)
    }

    pub(super) fn encode(self) -> Option<Stacktrace> {
        let frames: Vec<_> = self
            .frames
            .into_iter()
            .flatten()
            .filter(|f| f.line > 0)
            .map(|f| Frame {
                function: f.function.map(|s| s.name().into()),
                filename: Some(f.file.path().into()),
                lineno: Some(f.line.into()),
                in_app: Some(true),
                ..Frame::default()
            })
            .collect();
        (!frames.is_empty()).then_some(Stacktrace {
            frames,
            ..Stacktrace::default()
        })
    }
}

// Only allocate for service errors, never on the panic or request path.
#[derive(Debug)]
pub struct Failure(Option<Box<Stack>>);

impl Failure {
    pub(super) fn stack(&self) -> Stack {
        self.0.as_deref().copied().unwrap_or_default()
    }
}

impl snafu::GenerateImplicitData for Failure {
    #[track_caller]
    fn generate() -> Self {
        if !super::enabled() {
            return Self(None);
        }
        let mut stack = Stack::current();
        let loc = Location::caller();
        if let Some(file) = File::parse(loc.file()) {
            stack.push(Entry {
                file,
                function: None,
                line: loc.line(),
            });
        }
        Self(Some(Box::new(stack)))
    }
}

#[track_caller]
pub(crate) fn enter(site: Site) -> Option<Guard> {
    if !super::enabled() {
        return None;
    }
    Some(Stack::at(site).install())
}

#[track_caller]
pub(crate) fn scope<F: Future>(site: Site, future: F) -> impl Future<Output = F::Output> {
    let stack = if super::enabled() {
        Some(Stack::at(site))
    } else {
        None
    };
    scoped(stack, future)
}

async fn scoped<F: Future>(stack: Option<Stack>, future: F) -> F::Output {
    let Some(stack) = stack else {
        return future.await;
    };
    let mut future = pin!(future);
    poll_fn(|cx| {
        let _guard = stack.install();
        future.as_mut().poll(cx)
    })
    .await
}

pub(crate) fn inherit<F: FnOnce() -> T, T>(f: F) -> impl FnOnce() -> T {
    let parent = super::enabled().then(Stack::current);
    move || {
        let _guard = parent.map(Stack::install);
        f()
    }
}

#[cfg(test)]
mod tests {
    use super::{Entry, File, Site, Stack};

    #[test]
    fn rejects_lookalikes_and_keeps_innermost_frames() {
        for path in [
            "src/http/status.rs",
            "/tmp/crates/hitokoto-api/src/http/status.rs",
            r"C:\private\http\status.rs",
            r"\\host\src\http\status.rs",
            "crates/hitokoto-api/src/../src/http/status.rs",
            "crates/hitokoto-api/src/http/status.rs\n",
            "status.rs",
        ] {
            assert!(File::parse(path).is_none())
        }
        assert_eq!(
            File::parse(r"crates\hitokoto-api\src\http\status.rs"),
            Some(File::Status)
        );
        assert_eq!(
            File::parse(concat!(env!("CARGO_MANIFEST_DIR"), "/src/http/status.rs")),
            Some(File::Status)
        );
        let mut stack = Stack::default();
        assert!(stack.encode().is_none());
        for line in 1..=12 {
            stack.push(Entry {
                file: File::Status,
                function: Some(Site::Status),
                line,
            });
        }
        let frames = stack.encode().unwrap().frames;
        assert_eq!(frames.len(), 8);
        assert_eq!(frames[0].lineno, Some(5));
        assert_eq!(frames[7].lineno, Some(12));
        assert!(
            frames
                .iter()
                .all(|f| f.in_app == Some(true) && f.abs_path.is_none() && f.vars.is_empty())
        );
    }

    #[test]
    fn grouping_does_not_depend_on_frames_or_environment() {
        use crate::reporting::event::{Kind, PanicSite, Report};
        use crate::reporting::settings::Environment;

        let kind = Kind::Panic(PanicSite::Sentence);
        let mut stack = Stack::default();
        let bare = Report::new(kind, stack, false).event(Environment::Production);
        for line in 1..=12 {
            stack.push(Entry {
                file: File::Sentence,
                function: Some(Site::Sentence),
                line,
            });
            let event = Report::new(kind, stack, true).event(Environment::Staging);
            assert_ne!(bare.event_id, event.event_id);
            assert_eq!(bare.fingerprint, event.fingerprint);
        }
        let other = Report::new(Kind::Panic(PanicSite::Statistics), stack, true)
            .event(Environment::Staging);
        assert_ne!(bare.fingerprint, other.fingerprint);
    }

    #[test]
    fn restores_after_unwind() {
        let _ = std::panic::catch_unwind(|| {
            let mut stack = Stack::default();
            stack.push(Entry {
                file: File::Ping,
                function: Some(Site::Ping),
                line: 1,
            });
            let _guard = stack.install();
            assert!(Stack::current().encode().is_some());
            panic!("synthetic unwind");
        });
        assert!(Stack::current().encode().is_none());
    }

    #[tokio::test]
    async fn interleaved_polls_keep_their_own_stack() {
        let check = |line| {
            let mut stack = Stack::default();
            stack.push(Entry {
                file: File::Status,
                function: Some(Site::Status),
                line,
            });
            super::scoped(Some(stack), async move {
                for _ in 0..5 {
                    tokio::task::yield_now().await;
                    let f = Stack::current().encode().unwrap().frames;
                    assert_eq!(f.len(), 1);
                    assert_eq!(f[0].lineno, Some(line.into()));
                }
            })
        };
        tokio::join!(check(10), check(20));
        assert!(Stack::current().encode().is_none());
    }
}
