//! Drawing beside the world's next step.
//!
//! A frame has two halves on the processor: the world moves (`Engine::update`, `Engine::build_frame`), and the
//! renderer turns the frame into GPU commands, hands them in and shows the picture. The second half needs only the
//! renderer and the frame's own data (`FrameOwned`), so in the game window it runs on a thread of its own, while the
//! main thread already moves the world for the next frame.
//!
//! [`Lent`] keeps that safe without anybody having to think of it: it holds the renderer, gives it to the thread
//! ([`Lent::run`]), and whoever reaches for the renderer meanwhile (`engine.renderer.anything`) waits until it is
//! back. So the order of everything the renderer sees stays the same as with one thread. What costs time is reaching
//! for it early in `update`: keep such uses to moments that need them (a new mesh, a dent), not every frame.
//! (Timings go to `Engine::perf`, which needs no renderer.)

use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Mutex, OnceLock};

/// What comes after the frame's commands are handed in, on the same thread: showing the picture.
pub type After = Box<dyn FnOnce(&mut crate::renderer::Renderer) + Send>;

type Job<T> = (Box<T>, Box<dyn FnOnce(&mut T) + Send>);
type Panic = Box<dyn std::any::Any + Send>;
type Back<T> = (Box<T>, Option<Panic>);

struct Thread<T> {
    jobs: Sender<Job<T>>,
    back: Mutex<Receiver<Back<T>>>,
}

/// The renderer, or its place while the thread draws with it.
pub struct Lent<T: Send + 'static> {
    here: OnceLock<Box<T>>,
    thread: Option<Thread<T>>,
    /// what went wrong while drawing: raised by the next `run`, not by whoever happens to look at the renderer first
    failed: Mutex<Option<Panic>>,
}

/// `AUTBOT_RENDER_WAITS=1`: say how often each piece of code had to wait (or was the first to ask), to find what
/// reaches for the renderer too early in a frame. Printed after every 300 waits.
fn note_wait() {
    static ON: OnceLock<bool> = OnceLock::new();
    static SEEN: Mutex<(u32, Vec<(String, u32)>)> = Mutex::new((0, vec![]));
    if !*ON.get_or_init(|| std::env::var("AUTBOT_RENDER_WAITS").is_ok_and(|v| v != "0")) {
        return;
    }
    let trace = std::backtrace::Backtrace::force_capture().to_string();
    let own = |l: &str| l.contains("autbot::") && !l.contains("render_ahead") && !l.contains("<autbot::renderer::Renderer>") && !l.contains("guard");
    let who = trace.lines().filter(|l| own(l)).take(3).map(|l| l.split_once(": ").map_or(l, |x| x.1).trim()).collect::<Vec<_>>().join(" < ");
    let mut s = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    match s.1.iter_mut().find(|x| x.0 == who) {
        Some(x) => x.1 += 1,
        None => s.1.push((who, 1)),
    }
    s.0 += 1;
    if s.0 % 300 == 0 {
        s.1.sort_by_key(|x| std::cmp::Reverse(x.1));
        for (who, n) in s.1.drain(..) {
            println!("waited for the renderer {n} times of 300: {who}");
        }
    }
}

fn work<T>((mut thing, job): Job<T>) -> Back<T> {
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job(&mut thing)));
    (thing, r.err())
}

impl<T: Send + 'static> Lent<T> {
    pub fn new(thing: T) -> Self {
        Lent { here: OnceLock::from(Box::new(thing)), thread: None, failed: Mutex::new(None) }
    }

    /// Whether nobody would have to wait for it now.
    pub fn is_here(&self) -> bool {
        self.here.get().is_some()
    }

    /// Wait until the thread is done with it.
    pub fn wait(&self) {
        self.here.get_or_init(|| {
            note_wait();
            let thread = self.thread.as_ref().expect("it is here or with its thread");
            let (thing, failed) = thread.back.lock().unwrap_or_else(|e| e.into_inner()).recv().expect("the render thread gives it back");
            if failed.is_some() {
                *self.failed.lock().unwrap_or_else(|e| e.into_inner()) = failed;
            }
            thing
        });
    }

    /// Do `job` with it on its thread (started when first needed) and return at once; or here and now, when not `beside`.
    pub fn run(&mut self, beside: bool, job: impl FnOnce(&mut T) + Send + 'static) {
        self.wait();
        if let Some(p) = self.failed.lock().unwrap_or_else(|e| e.into_inner()).take() {
            std::panic::resume_unwind(p);
        }
        if beside && self.thread.is_none() {
            let (jobs, todo) = std::sync::mpsc::channel::<Job<T>>();
            let (done, back) = std::sync::mpsc::channel();
            let run = move || {
                crate::robust::step_forward();
                while let Ok(j) = todo.recv() {
                    if done.send(work(j)).is_err() {
                        break;
                    }
                }
            };
            match std::thread::Builder::new().name("render".into()).stack_size(16 << 20).spawn(run) {
                Ok(_) => self.thread = Some(Thread { jobs, back: Mutex::new(back) }),
                Err(e) => log::warn!("no render thread ({e}): drawing on the main thread"),
            }
        }
        let job: Job<T> = (self.here.take().expect("waited for above"), Box::new(job));
        let (thing, failed) = match self.thread.as_ref().filter(|_| beside) {
            Some(t) => match t.jobs.send(job) {
                Ok(()) => return,
                Err(e) => work(e.0),
            },
            None => work(job),
        };
        self.here = OnceLock::from(thing);
        if let Some(p) = failed {
            std::panic::resume_unwind(p);
        }
    }
}

impl<T: Send + 'static> std::ops::Deref for Lent<T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.wait();
        self.here.get().expect("waited for above")
    }
}

impl<T: Send + 'static> std::ops::DerefMut for Lent<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.wait();
        self.here.get_mut().expect("waited for above")
    }
}

impl<T: Send + 'static> Drop for Lent<T> {
    fn drop(&mut self) {
        // (the GPU's things go in the order their owner drops them, not while a frame is still being drawn)
        if !self.is_here()
            && let Some(t) = &self.thread
        {
            let _ = t.back.lock().unwrap_or_else(|e| e.into_inner()).recv();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whoever_reaches_for_it_sees_the_job_done() {
        let mut l = Lent::new(vec![0]);
        for i in 1..50 {
            l.run(true, move |v| {
                std::thread::sleep(std::time::Duration::from_micros(200));
                v.push(i);
            });
            if i % 3 == 0 {
                assert_eq!(l.last(), Some(&i));
                l.push(-i);
            }
        }
        l.retain(|x| *x >= 0);
        assert_eq!(*l, (0..50).collect::<Vec<i32>>());
        // and done at once without the thread
        l.run(false, |v| v.clear());
        assert!(l.is_here() && l.is_empty());
    }

    #[test]
    fn a_job_that_fails_is_raised_by_the_next_one() {
        let mut l = Lent::new(1);
        l.run(true, |_| std::panic::resume_unwind(Box::new("broken")));
        // looking at it works, and says nothing
        assert_eq!(*l, 1);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| l.run(true, |x| *x = 2)));
        assert_eq!(r.unwrap_err().downcast_ref::<&str>(), Some(&"broken"));
        l.run(true, |x| *x = 3);
        assert_eq!(*l, 3);
    }

    #[test]
    fn dropping_it_waits_for_the_job() {
        let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let d = done.clone();
        let mut l = Lent::new(());
        l.run(true, move |_| {
            std::thread::sleep(std::time::Duration::from_millis(20));
            d.store(true, std::sync::atomic::Ordering::SeqCst);
        });
        drop(l);
        assert!(done.load(std::sync::atomic::Ordering::SeqCst));
    }
}
