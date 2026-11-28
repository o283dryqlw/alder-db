//! Page transport.
//!
//! The tree only ever talks to a [`Pager`], so durability rules live here:
//! a page becomes visible only when `write`/`alloc` returns, and the root
//! pointer in the meta page (page 0) is written last. A crash before that
//! final write leaves the previous root reachable and the new pages orphaned.

use crate::page::Page;

pub type PageId = u32;
/// Slot of the meta page; never handed out by `alloc`.
pub const ROOT_PAGE: PageId = 0;
/// `root` value meaning "no tree yet".
pub const NO_ROOT: PageId = u32::MAX;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// Write budget exhausted: the simulated crash point.
    Crash,
    Missing(PageId),
    /// Input pairs were not strictly increasing; index of the first offender.
    Unsorted(usize),
    Checksum(PageId),
}

pub trait Pager {
    fn read(&self, id: PageId) -> Result<Page, Error>;
    /// Number of addressable slots, meta page included.
    fn page_count(&self) -> usize;
    fn write(&mut self, id: PageId, page: &Page) -> Result<(), Error>;
    fn alloc(&mut self, page: &Page) -> Result<PageId, Error>;
}

/// In-memory pager with an optional write budget and snapshotting.
#[derive(Clone, Default)]
pub struct MemoryPager {
    pages: Vec<Option<Page>>,
    /// Remaining writes before every subsequent call fails with `Crash`.
    budget: Option<usize>,
}

impl MemoryPager {
    pub fn new() -> Self {
        MemoryPager {
            pages: vec![Some(Page::meta(NO_ROOT))],
            budget: None,
        }
    }

    /// Pager that fails after `writes` successful page writes.
    pub fn with_budget(writes: usize) -> Self {
        MemoryPager {
            budget: Some(writes),
            ..MemoryPager::new()
        }
    }

    /// Deep copy for replaying a crash from the surviving bytes.
    pub fn snapshot(&self) -> Self {
        self.clone()
    }

    /// Same bytes, duplicate writes allowed again (recovery reads).
    pub fn without_budget(mut self) -> Self {
        self.budget = None;
        self
    }

    fn charge(&mut self) -> Result<(), Error> {
        match self.budget {
            Some(0) => Err(Error::Crash),
            Some(n) => {
                self.budget = Some(n - 1);
                Ok(())
            }
            None => Ok(()),
        }
    }
}

impl Pager for MemoryPager {
    fn page_count(&self) -> usize {
        self.pages.len()
    }

    fn read(&self, id: PageId) -> Result<Page, Error> {
        let page = self
            .pages
            .get(id as usize)
            .and_then(|slot| slot.clone())
            .ok_or(Error::Missing(id))?;
        if !page.checksum_ok() {
            return Err(Error::Checksum(id));
        }
        Ok(page)
    }

    fn write(&mut self, id: PageId, page: &Page) -> Result<(), Error> {
        if id as usize >= self.pages.len() {
            return Err(Error::Missing(id));
        }
        self.charge()?;
        let mut sealed = page.clone();
        sealed.seal();
        self.pages[id as usize] = Some(sealed);
        Ok(())
    }

    fn alloc(&mut self, page: &Page) -> Result<PageId, Error> {
        self.charge()?;
        let mut sealed = page.clone();
        sealed.seal();
        self.pages.push(Some(sealed));
        Ok((self.pages.len() - 1) as PageId)
    }
}
