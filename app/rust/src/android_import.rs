// SPDX-License-Identifier: GPL-3.0-or-later
//! The entry the Android import service calls (Kotlin class
//! `org.dhruvanav.dhruva.ImportNative`).
//!
//! The service's worker threads ask the process-wide job (`import_job`) for
//! the next file, open it through the document provider and hand the
//! descriptor over. They go straight to the job registry, not through an
//! `Engine`, so they work while no Dart engine exists (the activity was
//! swiped away and only the service runs). An unknown id gives `None`, a
//! "stopped" word or nothing at all, never a panic.
//!
//! The functions in this file are plain Rust and are tested on Linux. The
//! JNI wrappers at the end are Android only; they only convert types and
//! catch panics.

// Only the JNI wrappers (Android) and the tests use these.
#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use dhruva_engine::import_job::{self, JobEnd};

/// The next file of job `id` as `"<index>\t<docUri>"`, or `None` when no
/// file is left, the job was stopped or failed, or there is no such job.
pub fn next_line(id: &str) -> Option<String> {
    let (index, doc) = import_job::get(id)?.next()?;
    Some(format!("{index}\t{doc}"))
}

/// Copy file `index` of job `id` from the descriptor `fd`. `None` when it
/// worked, else the error text.
///
/// Ownership: a descriptor `fd >= 0` is Rust's from this call on (Kotlin
/// detached it) and is closed when the call ends, whatever the result,
/// also when the job is unknown. A negative `fd` is an error and nothing
/// is closed.
pub fn copy_fd(id: &str, index: i32, fd: i32) -> Option<String> {
    #[cfg(unix)]
    {
        use std::os::fd::FromRawFd;
        if fd < 0 {
            return Some(format!("bad file descriptor {fd}"));
        }
        // SAFETY: `fd` is not negative, and the caller passes one it owns
        // and has detached (`ParcelFileDescriptor.detachFd`), so nothing
        // else closes it: `File` may.
        let file = unsafe { std::fs::File::from_raw_fd(fd) };
        let Ok(index) = usize::try_from(index) else {
            return Some(format!("bad file index {index}"));
        };
        let Some(job) = import_job::get(id) else {
            return Some("no such import".to_owned());
        };
        job.copy(index, file).err().map(|e| e.to_string())
    }
    #[cfg(not(unix))]
    {
        let _ = (id, index, fd);
        Some("importing from a descriptor needs Unix".to_owned())
    }
}

/// File `index` of job `id` could not be opened: the job stops with it
/// named. An unknown job or index does nothing.
pub fn fail_file(id: &str, index: i32, message: &str) {
    if let (Some(job), Ok(index)) = (import_job::get(id), usize::try_from(index)) {
        job.fail(index, message);
    }
}

/// End job `id` (call once, after every worker returned) and say how it
/// ended: `"done"`, `"cancelled"`, `"stopped"` or `"stopped\t<why>"`. An
/// unknown job (already finished) reads `"stopped"`.
pub fn finish_word(id: &str) -> String {
    match import_job::get(id) {
        Some(job) => end_word(&job.finish()),
        None => "stopped".to_owned(),
    }
}

fn end_word(end: &JobEnd) -> String {
    match end {
        JobEnd::Done(_) => "done".to_owned(),
        JobEnd::Cancelled => "cancelled".to_owned(),
        JobEnd::Stopped(None) => "stopped".to_owned(),
        JobEnd::Stopped(Some(why)) => format!("stopped\t{why}"),
    }
}

/// Ask job `id` to stop, keeping what is copied. An unknown job does
/// nothing.
pub fn stop_job(id: &str) {
    if let Some(job) = import_job::get(id) {
        job.stop();
    }
}

/// `[bytesDone, bytesTotal, filesDone, filesTotal]` of job `id`, or `None`
/// when there is no such job.
pub fn progress_of(id: &str) -> Option<[i64; 4]> {
    let s = import_job::get(id)?.snapshot();
    let n = |v: u64| i64::try_from(v).unwrap_or(i64::MAX);
    Some([
        n(s.bytes_done.min(s.bytes_total)),
        n(s.bytes_total),
        n(s.files_done as u64),
        n(s.files_total as u64),
    ])
}

#[cfg(target_os = "android")]
mod jni_entry {
    //! `org.dhruvanav.dhruva.ImportNative`: static native methods. Each only
    //! converts types and calls the plain function above, inside
    //! `catch_unwind`: a panic must not unwind into the JVM.

    use super::*;
    use jni::JNIEnv;
    use jni::objects::{JClass, JString};
    use jni::sys::{jint, jlongArray, jstring};
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::ptr::null_mut;

    fn text(env: &mut JNIEnv, s: &JString) -> Option<String> {
        env.get_string(s).ok().map(String::from)
    }

    fn jstr(env: &mut JNIEnv, s: &str) -> jstring {
        env.new_string(s)
            .map(|j| j.into_raw())
            .unwrap_or(null_mut())
    }

    /// `next(id: String): String?`
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_org_dhruvanav_dhruva_ImportNative_next(
        mut env: JNIEnv,
        _class: JClass,
        id: JString,
    ) -> jstring {
        let line = catch_unwind(AssertUnwindSafe(|| {
            text(&mut env, &id).and_then(|id| next_line(&id))
        }));
        match line {
            Ok(Some(l)) => jstr(&mut env, &l),
            _ => null_mut(),
        }
    }

    /// `copy(id: String, index: Int, fd: Int): String?`
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_org_dhruvanav_dhruva_ImportNative_copy(
        mut env: JNIEnv,
        _class: JClass,
        id: JString,
        index: jint,
        fd: jint,
    ) -> jstring {
        let res = catch_unwind(AssertUnwindSafe(|| match text(&mut env, &id) {
            Some(id) => copy_fd(&id, index, fd),
            // The id could not be read: still take the descriptor.
            None => copy_fd("", index, fd),
        }));
        let err = match res {
            Ok(None) => return null_mut(),
            Ok(Some(e)) => e,
            Err(_) => "the import crashed".to_owned(),
        };
        jstr(&mut env, &err)
    }

    /// `fail(id: String, index: Int, message: String)`
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_org_dhruvanav_dhruva_ImportNative_fail(
        mut env: JNIEnv,
        _class: JClass,
        id: JString,
        index: jint,
        message: JString,
    ) {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            if let (Some(id), Some(message)) = (text(&mut env, &id), text(&mut env, &message)) {
                fail_file(&id, index, &message);
            }
        }));
    }

    /// `finish(id: String): String`
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_org_dhruvanav_dhruva_ImportNative_finish(
        mut env: JNIEnv,
        _class: JClass,
        id: JString,
    ) -> jstring {
        let word = catch_unwind(AssertUnwindSafe(|| {
            text(&mut env, &id).map_or_else(|| "stopped".to_owned(), |id| finish_word(&id))
        }))
        .unwrap_or_else(|_| "stopped\tthe import crashed".to_owned());
        jstr(&mut env, &word)
    }

    /// `stop(id: String)`
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_org_dhruvanav_dhruva_ImportNative_stop(
        mut env: JNIEnv,
        _class: JClass,
        id: JString,
    ) {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            if let Some(id) = text(&mut env, &id) {
                stop_job(&id);
            }
        }));
    }

    /// `progress(id: String): LongArray?`
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_org_dhruvanav_dhruva_ImportNative_progress(
        mut env: JNIEnv,
        _class: JClass,
        id: JString,
    ) -> jlongArray {
        let p = catch_unwind(AssertUnwindSafe(|| {
            text(&mut env, &id).and_then(|id| progress_of(&id))
        }));
        let Ok(Some(p)) = p else {
            return null_mut();
        };
        let Ok(arr) = env.new_long_array(4) else {
            return null_mut();
        };
        if env.set_long_array_region(&arr, 0, &p).is_err() {
            return null_mut();
        }
        arr.into_raw()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dhruva_engine::import::{self, SourceEntry};
    use dhruva_engine::import_job::{self, Job, JobEnd};
    use std::sync::Arc;

    fn entry(name: &str, size: u64, doc: &str) -> SourceEntry {
        SourceEntry {
            rel_path: name.into(),
            size,
            modified_ms: 1,
            doc: doc.into(),
        }
    }

    /// A started job of two files, in its own library folder.
    fn job(dir: &tempfile::TempDir) -> Arc<Job> {
        let plan = import::plan_files(
            dir.path(),
            vec![
                entry("a.kap", 5, "content://doc/a"),
                entry("b.kap", 3, "content://doc/b"),
            ],
            |_| Ok(1 << 40),
        )
        .unwrap();
        import_job::start(plan).unwrap()
    }

    #[test]
    fn next_line_format() {
        let dir = tempfile::tempdir().unwrap();
        let j = job(&dir);
        assert_eq!(next_line(j.id()).as_deref(), Some("0\tcontent://doc/a"));
        assert_eq!(next_line(j.id()).as_deref(), Some("1\tcontent://doc/b"));
        // Nothing left; and an unknown job has nothing.
        assert_eq!(next_line(j.id()), None);
        assert_eq!(next_line("no-such-job"), None);
        j.cancel();
        j.finish();
    }

    #[cfg(unix)]
    #[test]
    fn copy_fd_refuses_negative_fd() {
        let dir = tempfile::tempdir().unwrap();
        let j = job(&dir);
        let err = copy_fd(j.id(), 0, -1).expect("an error");
        assert!(err.contains("-1"), "{err}");
        // A bad index is an error too; nothing was copied.
        assert!(copy_fd(j.id(), -1, -1).is_some());
        assert_eq!(progress_of(j.id()).unwrap()[0], 0);
        j.cancel();
        j.finish();
    }

    #[cfg(unix)]
    #[test]
    fn copy_fd_copies_and_owns_the_descriptor() {
        use std::os::fd::IntoRawFd;
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src.bin");
        std::fs::write(&src, b"hello").unwrap();
        let j = job(&dir);
        let (i, _) = j.next().unwrap();
        assert_eq!(i, 0);
        let fd = std::fs::File::open(&src).unwrap().into_raw_fd();
        assert_eq!(copy_fd(j.id(), 0, fd), None);
        assert_eq!(progress_of(j.id()).unwrap(), [5, 8, 1, 2]);
        // An unknown job is an error; the descriptor is closed, not leaked
        // (it is taken before the job is looked up).
        let fd = std::fs::File::open(&src).unwrap().into_raw_fd();
        assert!(copy_fd("no-such-job", 0, fd).is_some());
        j.cancel();
        j.finish();
    }

    #[test]
    fn finish_word_forms() {
        let dir = tempfile::tempdir().unwrap();
        let j = job(&dir);
        stop_job(j.id());
        assert_eq!(finish_word(j.id()), "stopped");
        // Gone now: a later caller, or an unknown id, reads "stopped".
        assert_eq!(finish_word(j.id()), "stopped");
        assert_eq!(progress_of(j.id()), None);

        assert_eq!(end_word(&JobEnd::Done("/x".into())), "done");
        assert_eq!(end_word(&JobEnd::Cancelled), "cancelled");
        assert_eq!(end_word(&JobEnd::Stopped(None)), "stopped");
        assert_eq!(
            end_word(&JobEnd::Stopped(Some("a.kap: disk full".into()))),
            "stopped\ta.kap: disk full"
        );
    }

    #[test]
    fn fail_names_the_file_and_stops_next() {
        let dir = tempfile::tempdir().unwrap();
        let j = job(&dir);
        fail_file(j.id(), 0, "could not open");
        fail_file("no-such-job", 0, "ignored");
        assert_eq!(next_line(j.id()), None);
        assert_eq!(finish_word(j.id()), "stopped\ta.kap: could not open");
    }
}
