//! Which compiled code lies on which guest page, so that a store to a page finds that page's code without looking at
//! all of it.

use std::collections::BTreeSet;

/// `(page number, entry pc)` of everything compiled.
#[derive(Debug, Default)]
pub struct PageIndex(BTreeSet<(u64, u64)>);

impl PageIndex {
    fn keys(pc: u64, ranges: impl Iterator<Item = (u64, u64)>) -> impl Iterator<Item = (u64, u64)> {
        ranges
            .filter(|(start, end)| end > start)
            .flat_map(move |(start, end)| (start >> 12..=(end - 1) >> 12).map(move |page| (page, pc)))
    }

    /// The code entered at `pc` was compiled from the guest addresses `ranges` (`[start, end)` each).
    pub fn insert(&mut self, pc: u64, ranges: impl Iterator<Item = (u64, u64)>) {
        self.0.extend(Self::keys(pc, ranges));
    }

    /// Undoes [`Self::insert`] with the same arguments.
    pub fn remove(&mut self, pc: u64, ranges: impl Iterator<Item = (u64, u64)>) {
        for key in Self::keys(pc, ranges) {
            self.0.remove(&key);
        }
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// The entry pcs of the code on any of `pages`, each once.
    pub fn on_pages(&self, mut pages: Vec<u64>) -> Vec<u64> {
        pages.sort_unstable();
        pages.dedup();
        let on = |page| self.0.range((page, 0)..=(page, u64::MAX)).map(|&(_, pc)| pc);
        let mut code: Vec<u64> = pages.into_iter().flat_map(on).collect();
        code.sort_unstable();
        code.dedup();
        code
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_is_found_on_every_page_it_touches_until_it_is_removed() {
        let mut index = PageIndex::default();
        // one block across pages 1 and 2 with a second range on page 9, one block that ends where page 2 starts
        let across = [(0x1FF8, 0x2004), (0x9000, 0x9010)];
        index.insert(0x1FF8, across.into_iter());
        index.insert(0x1F00, [(0x1F00, 0x2000)].into_iter());
        let on = |index: &PageIndex, pages: &[u64]| index.on_pages(pages.to_vec());
        assert_eq!(on(&index, &[1, 1, 2]), [0x1F00, 0x1FF8]);
        assert_eq!(on(&index, &[2]), [0x1FF8]);
        assert_eq!(on(&index, &[9]), [0x1FF8]);
        assert_eq!(on(&index, &[0, 3, 8]), [0; 0]);
        index.remove(0x1FF8, across.into_iter());
        assert_eq!(on(&index, &[1, 2, 9]), [0x1F00]);
    }
}
