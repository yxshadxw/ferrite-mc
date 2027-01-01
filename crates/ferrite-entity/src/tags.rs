//! The `/tag` names of an entity.

use std::collections::BTreeSet;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

static EMPTY: BTreeSet<String> = BTreeSet::new();

/// A copy-on-write set of names. The state published for commands every tick shares it with the
/// entity, so copying it and seeing that it did not change cost one pointer.
#[derive(Debug, Clone, Default)]
pub struct Tags(Option<Arc<BTreeSet<String>>>);

impl Deref for Tags {
    type Target = BTreeSet<String>;

    fn deref(&self) -> &Self::Target {
        self.0.as_deref().unwrap_or(&EMPTY)
    }
}

impl DerefMut for Tags {
    fn deref_mut(&mut self) -> &mut Self::Target {
        Arc::make_mut(self.0.get_or_insert_default())
    }
}

impl PartialEq for Tags {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (None, None) => true,
            (Some(a), Some(b)) if Arc::ptr_eq(a, b) => true,
            _ => **self == **other,
        }
    }
}

impl From<BTreeSet<String>> for Tags {
    fn from(names: BTreeSet<String>) -> Self {
        Self((!names.is_empty()).then(|| Arc::new(names)))
    }
}

impl FromIterator<String> for Tags {
    fn from_iter<I: IntoIterator<Item = String>>(names: I) -> Self {
        names.into_iter().collect::<BTreeSet<_>>().into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_keeps_its_names_when_the_original_changes() {
        let mut tags = Tags::default();
        assert!(tags.is_empty());
        assert!(tags.insert("boss".into()));
        let copy = tags.clone();
        assert_eq!(copy, tags);
        tags.insert("arena".into());
        assert_ne!(copy, tags);
        assert_eq!(copy.len(), 1);
        tags.remove("arena");
        assert_eq!(copy, tags);
    }

    #[test]
    fn an_emptied_set_equals_one_that_was_never_filled() {
        let mut tags: Tags = ["boss".to_owned()].into_iter().collect();
        tags.remove("boss");
        assert_eq!(tags, Tags::default());
        assert_eq!(Tags::default(), tags);
        assert_eq!(Tags::from(BTreeSet::new()), tags);
    }
}
