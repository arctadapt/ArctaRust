//! UI-independent workspace state for a future native desktop frontend.
use crate::{explorer::{Listing, Navigator}, search::{self, Filter, Index, MAX_RESULTS}};
use std::{io, path::{Path, PathBuf}, sync::{Arc, atomic::{AtomicBool, Ordering}}, thread::{self, JoinHandle}};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Explorer,
    Search,
    Monitor,
    Dock,
    Settings,
}
struct NavigationJob {
    handle: JoinHandle<io::Result<(Navigator, Listing)>>,
    new_root: bool,
    cancelled: bool,
}
struct SearchJob {
    cancel: Arc<AtomicBool>,
    handle: JoinHandle<io::Result<Index>>,
}
#[derive(Default)]
pub struct Workspace {
    pub page: Page,
    pub preferences: crate::preferences::Preferences,
    pub monitor: crate::monitor::MonitorState,
    navigator: Option<Navigator>,
    listing: Option<Listing>,
    job: Option<SearchJob>,
    navigation: Option<NavigationJob>,
    results: Option<Index>,
}
impl Workspace {
    pub fn navigator(&self) -> Option<&Navigator> { self.navigator.as_ref() }
    pub fn listing(&self) -> Option<&Listing> { self.listing.as_ref() }
    pub fn results(&self) -> Option<&Index> { self.results.as_ref() }
    pub fn busy(&self) -> bool { self.job.is_some() || self.navigation.is_some() }
    pub fn select_root(&mut self, path: &Path) -> io::Result<()> {
        if self.busy() { return Err(io::Error::other("Cancel or finish search before changing root")); }
        let nav = Navigator::new(path)?;
        let listing = nav.listing()?;
        self.navigator = Some(nav);
        self.listing = Some(listing);
        self.results = None;
        Ok(())
    }
    pub fn browse(&mut self, relative: &Path) -> io::Result<()> {
        if self.busy() { return Err(io::Error::other("Workspace is busy")); }
        let mut nav = self.navigator.clone().ok_or_else(|| io::Error::other("Choose a root"))?;
        nav.navigate_relative(relative)?;
        let listing = nav.listing()?;
        self.navigator = Some(nav);
        self.listing = Some(listing);
        Ok(())
    }
    // Keep filesystem calls off the UI thread. One navigation or search job at a time.
    pub fn request_root(&mut self, root: PathBuf) -> io::Result<()> {
        if self.busy() { return Err(io::Error::other("Workspace is busy")); }
        let handle = thread::Builder::new().name("arcta-navigation".into()).spawn(move || {
            let nav = Navigator::new(&root)?;
            let listing = nav.listing()?;
            Ok((nav, listing))
        })?;
        self.navigation = Some(NavigationJob { handle, new_root: true, cancelled: false });
        Ok(())
    }
    pub fn request_browse(&mut self, relative: PathBuf) -> io::Result<()> {
        if self.busy() { return Err(io::Error::other("Workspace is busy")); }
        let mut nav = self.navigator.clone().ok_or_else(|| io::Error::other("Choose a root"))?;
        let handle = thread::Builder::new().name("arcta-navigation".into()).spawn(move || {
            nav.navigate_relative(&relative)?;
            let listing = nav.listing()?;
            Ok((nav, listing))
        })?;
        self.navigation = Some(NavigationJob { handle, new_root: false, cancelled: false });
        Ok(())
    }
    // Cancellation discards the pending result; it does not interrupt blocked filesystem I/O.
    pub fn cancel_navigation(&mut self) {
        if let Some(job) = &mut self.navigation { job.cancelled = true; }
    }
    pub fn poll_navigation(&mut self) -> io::Result<bool> {
        if !self.navigation.as_ref().is_some_and(|j| j.handle.is_finished()) { return Ok(false); }
        let Some(job) = self.navigation.take() else { return Ok(false); };
        let result = job.handle.join().map_err(|_| io::Error::other("Navigation worker failed"))?;
        if !job.cancelled {
            let (nav, listing) = result?;
            self.navigator = Some(nav);
            self.listing = Some(listing);
            if job.new_root { self.results = None; }
        }
        Ok(true)
    }
    pub fn start_search(&mut self, mut filter: Filter) -> io::Result<()> {
        if self.busy() { return Err(io::Error::other("Search already running")); }
        let root = self.navigator.as_ref().ok_or_else(|| io::Error::other("Choose a root"))?.root().to_path_buf();
        if filter.name.len() > 1024 || filter.name.contains('\0')
            || filter.ext.as_ref().is_some_and(|s| s.len() > 128 || s.contains(['/', '\\', '\0']))
            || matches!((filter.min, filter.max), (Some(a), Some(b)) if a > b)
            || matches!((filter.since, filter.before), (Some(a), Some(b)) if a > b) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "Invalid search filters"));
        }
        filter.name = filter.name.to_lowercase();
        filter.ext = filter.ext.map(|s| s.trim_start_matches('.').to_lowercase());
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        let handle = thread::Builder::new().name("arcta-search".into()).spawn(move || {
            let mut index = search::index(&root, &flag)?;
            index.records.retain(|r| filter.matches(r));
            index.records.sort_by(|a,b| a.relative.cmp(&b.relative));
            if index.records.len() > MAX_RESULTS {
                index.records.truncate(MAX_RESULTS);
                index.limited = true;
            }
            Ok(index)
        })?;
        self.job = Some(SearchJob { cancel, handle });
        self.page = Page::Search;
        Ok(())
    }
    pub fn cancel_search(&self) {
        if let Some(job) = &self.job { job.cancel.store(true, Ordering::Relaxed); }
    }
    // Call from a frontend tick. Never join an unfinished worker.
    pub fn poll_search(&mut self) -> io::Result<bool> {
        if !self.job.as_ref().is_some_and(|j| j.handle.is_finished()) { return Ok(false); }
        let Some(job) = self.job.take() else { return Ok(false); };
        self.results = Some(job.handle.join().map_err(|_| io::Error::other("Search worker failed"))??);
        Ok(true)
    }
}
impl Drop for Workspace {
    fn drop(&mut self) { self.cancel_search(); }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn workspace_requires_root_and_validates_ranges() {
        let mut w = Workspace::default();
        assert_eq!(w.page, Page::Explorer);
        assert!(w.start_search(Filter::default()).is_err());
        let root = std::env::temp_dir().join(format!("arcta-state-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&root).unwrap();
        struct Fixture(std::path::PathBuf);
        impl Drop for Fixture { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
        let t = Fixture(root);
        std::fs::write(t.0.join("report.txt"), b"abc").unwrap();
        w.request_root(t.0.clone()).unwrap();
        assert!(w.busy());
        assert!(w.start_search(Filter::default()).is_err());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !w.poll_navigation().unwrap() {
            assert!(std::time::Instant::now() < deadline);
            thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!w.busy());
        w.request_browse(PathBuf::new()).unwrap();
        w.cancel_navigation();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !w.poll_navigation().unwrap() {
            assert!(std::time::Instant::now() < deadline);
            thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(w.listing().unwrap().entries.len(), 1);
        assert!(w.browse(Path::new("..")).is_err());
        assert!(w.start_search(Filter { min: Some(4), max: Some(1), ..Default::default() }).is_err());
        w.start_search(Filter { name: "REPORT".into(), ..Default::default() }).unwrap();
        assert!(w.select_root(&t.0).is_err());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !w.poll_search().unwrap() {
            assert!(std::time::Instant::now() < deadline);
            thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(w.results().unwrap().records.len(), 1);
        assert!(!w.busy());
    }
}
