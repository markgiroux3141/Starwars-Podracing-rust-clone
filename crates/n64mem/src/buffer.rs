//! The buffer behind [`Rdram`](crate::Rdram). Tests copy and compare 8 MB several times a case, though a case
//! writes a few KB. On Windows the system tells which pages were written (a write watch), so a copy costs what was
//! written: every buffer has a base (zeros, or what [`Buffer::freeze`] kept) and equals it but in its written pages.
//! Elsewhere it is a plain allocation.

pub(crate) use imp::Buffer;

#[cfg(windows)]
mod imp {
    use crate::RDRAM_SIZE;
    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::ptr::null_mut;
    use std::sync::{Arc, OnceLock};

    extern "system" {
        fn VirtualAlloc(address: *mut c_void, size: usize, kind: u32, protect: u32) -> *mut c_void;
        fn VirtualFree(address: *mut c_void, size: usize, kind: u32) -> i32;
        fn GetWriteWatch(flags: u32, base: *mut c_void, size: usize, addresses: *mut *mut c_void, count: *mut usize, granularity: *mut u32) -> u32;
        fn ResetWriteWatch(base: *mut c_void, size: usize) -> u32;
    }
    const RESERVE_WATCH: u32 = 0x2000 | 0x20_0000;
    const COMMIT: u32 = 0x1000;
    const READ_WRITE: u32 = 4;
    const RELEASE: u32 = 0x8000;

    const WORDS: usize = RDRAM_SIZE / 4;
    const PAGE: usize = 4096;
    const PAGE_WORDS: usize = PAGE / 4;
    /// Before and after a region: addresses without memory, so what reads past RDRAM faults, and doesn't find the next
    /// region there one time and nothing another.
    const GUARD: usize = 0x1_0000;
    /// Regions a thread keeps for its next copies.
    const KEPT: usize = 8;

    /// What a buffer holds in the pages that weren't written; `None`: zeros.
    type Base = Arc<Option<Box<[u32]>>>;

    /// `RDRAM_SIZE` bytes of the system's memory with a write watch.
    struct Region(*mut u32);

    impl Region {
        fn new() -> Self {
            // SAFETY: a new allocation; the result is checked.
            let p = unsafe { VirtualAlloc(null_mut(), RDRAM_SIZE + 2 * GUARD, RESERVE_WATCH, READ_WRITE) };
            assert!(!p.is_null(), "no addresses for RDRAM");
            // SAFETY: inside what was just reserved.
            let p = unsafe { VirtualAlloc(p.cast::<u8>().add(GUARD).cast(), RDRAM_SIZE, COMMIT, READ_WRITE) };
            assert!(!p.is_null(), "no memory for RDRAM");
            Self(p.cast())
        }
        /// The pages written since the watch was last reset, by number.
        fn written(&self) -> Vec<usize> {
            let mut at = vec![null_mut(); RDRAM_SIZE / PAGE];
            let (mut n, mut size) = (at.len(), 0);
            // SAFETY: the region is watched whole; `at` has room for all its pages.
            let failed = unsafe { GetWriteWatch(0, self.0.cast(), RDRAM_SIZE, at.as_mut_ptr(), &mut n, &mut size) };
            assert!(failed == 0 && size as usize == PAGE, "GetWriteWatch");
            at[..n].iter().map(|&a| (a as usize - self.0 as usize) / PAGE).collect()
        }
        fn reset(&self) {
            // SAFETY: the region is watched whole.
            assert!(unsafe { ResetWriteWatch(self.0.cast(), RDRAM_SIZE) } == 0, "ResetWriteWatch");
        }
        fn words(&self) -> &[u32] {
            // SAFETY: committed, aligned and initialised (the system gives zeros).
            unsafe { std::slice::from_raw_parts(self.0, WORDS) }
        }
        fn words_mut(&mut self) -> &mut [u32] {
            // SAFETY: as `words`, and exclusive.
            unsafe { std::slice::from_raw_parts_mut(self.0, WORDS) }
        }
    }

    impl Drop for Region {
        fn drop(&mut self) {
            // SAFETY: allocated by `new`, freed once.
            unsafe { VirtualFree(self.0.cast::<u8>().sub(GUARD).cast(), 0, RELEASE) };
        }
    }

    thread_local! {
        /// Regions that equal their base, none of their pages written.
        static CLEAN: RefCell<Vec<(Base, Region)>> = const { RefCell::new(Vec::new()) };
    }

    fn page(k: usize) -> std::ops::Range<usize> {
        k * PAGE_WORDS..(k + 1) * PAGE_WORDS
    }

    pub(crate) struct Buffer {
        base: Base,
        /// Taken only by `drop`.
        region: Option<Region>,
    }

    // SAFETY: the region is owned memory; shared access only reads it (and the system's record of its pages).
    unsafe impl Send for Buffer {}
    // SAFETY: as above.
    unsafe impl Sync for Buffer {}

    impl Buffer {
        pub(crate) fn zeroed() -> Self {
            static ZEROS: OnceLock<Base> = OnceLock::new();
            Self::of(ZEROS.get_or_init(|| Arc::new(None)))
        }

        /// A buffer that equals `base`.
        fn of(base: &Base) -> Self {
            let kept = CLEAN.with_borrow_mut(|c| c.iter().position(|(b, _)| Arc::ptr_eq(b, base)).map(|k| c.swap_remove(k).1));
            let region = kept.unwrap_or_else(|| {
                let mut r = Region::new();
                if let Some(words) = &**base {
                    r.words_mut().copy_from_slice(words);
                    r.reset();
                }
                r
            });
            Self { base: base.clone(), region: Some(region) }
        }

        /// What it holds now is the base of its later copies, which so have nothing to copy.
        pub(crate) fn freeze(&mut self) {
            self.base = Arc::new(Some(self.words().into()));
            self.region().reset();
        }

        fn region(&self) -> &Region {
            self.region.as_ref().expect("a buffer in use")
        }

        pub(crate) fn words(&self) -> &[u32] {
            self.region().words()
        }

        pub(crate) fn words_mut(&mut self) -> &mut [u32] {
            self.region.as_mut().expect("a buffer in use").words_mut()
        }
    }

    impl Clone for Buffer {
        fn clone(&self) -> Self {
            let mut b = Self::of(&self.base);
            for k in self.region().written() {
                b.words_mut()[page(k)].copy_from_slice(&self.words()[page(k)]);
            }
            b
        }
    }

    impl PartialEq for Buffer {
        fn eq(&self, other: &Self) -> bool {
            if !Arc::ptr_eq(&self.base, &other.base) {
                return self.words() == other.words();
            }
            let same = |b: &Self| b.region().written().into_iter().all(|k| self.words()[page(k)] == other.words()[page(k)]);
            let equal = same(self) && same(other);
            static CHECKED: OnceLock<bool> = OnceLock::new();
            if *CHECKED.get_or_init(|| std::env::var_os("RDRAM_CHECK").is_some()) {
                assert_eq!(equal, self.words() == other.words(), "the written pages don't tell the whole difference");
            }
            equal
        }
    }

    impl Drop for Buffer {
        fn drop(&mut self) {
            let Some(mut region) = self.region.take() else { return };
            // (While the thread ends there is nothing to keep it in.)
            let _ = CLEAN.try_with(|c| {
                let Ok(mut c) = c.try_borrow_mut() else { return };
                if c.len() >= KEPT {
                    return;
                }
                for k in region.written() {
                    match &*self.base {
                        Some(words) => region.words_mut()[page(k)].copy_from_slice(&words[page(k)]),
                        None => region.words_mut()[page(k)].fill(0),
                    }
                }
                region.reset();
                c.push((self.base.clone(), region));
            });
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use crate::RDRAM_SIZE;

    #[derive(Clone, PartialEq)]
    pub(crate) struct Buffer(Box<[u32]>);

    impl Buffer {
        pub(crate) fn zeroed() -> Self {
            Self(vec![0u32; RDRAM_SIZE / 4].into_boxed_slice())
        }
        pub(crate) fn freeze(&mut self) {}
        pub(crate) fn words(&self) -> &[u32] {
            &self.0
        }
        pub(crate) fn words_mut(&mut self) -> &mut [u32] {
            &mut self.0
        }
    }
}
