// Imports
use super::StrokeKey;
use p2d::bounding_volume::Aabb;
use p2d::math::Vector2;
use rstar::primitives::GeomWithData;
use std::collections::HashMap;

/// The rtree object that holds the bounds and [StrokeKey].
type KeyTreeObject = GeomWithData<rstar::primitives::Rectangle<[f64; 2]>, StrokeKey>;

#[derive(Debug, Default)]
/// A Rtree with [StrokeKey]'s as associated data.
///
/// Used for faster spatial queries.
pub(super) struct KeyTree(
    rstar::RTree<KeyTreeObject, rstar::DefaultParams>,
    // The bounds each key was stored with, to find its object without walking the tree.
    HashMap<StrokeKey, Aabb>,
);

impl KeyTree {
    /// Insert a new tree object with the given [StrokeKey] and bounds.
    pub(crate) fn insert_with_key(&mut self, key: StrokeKey, bounds: Aabb) {
        if self.1.contains_key(&key) {
            self.remove_with_key(key);
        }
        self.1.insert(key, bounds);
        self.0.insert(new_keytree_object(key, bounds));
    }

    /// Removes the [KeyTreeObject] for the given key.
    pub(crate) fn remove_with_key(&mut self, key: StrokeKey) -> Option<KeyTreeObject> {
        let bounds = self.1.remove(&key)?;

        self.0
            .remove(&new_keytree_object(key, bounds))
            // Bounds that don't equal themselves (NaN) can't be found by their envelope.
            .or_else(|| {
                let object = self.0.iter().find(|&object| object.data == key)?.to_owned();
                self.0.remove(&object)
            })
    }

    /// Update the Tree with new bounds for the given key.
    ///
    /// Has to be called when the geometry of the stroke has changed.
    pub(crate) fn update_with_key(&mut self, key: StrokeKey, new_bounds: Aabb) {
        self.remove_with_key(key);
        self.insert_with_key(key, new_bounds);
    }

    /// Return the keys that intersect with the given bounds.
    pub(crate) fn keys_intersecting_bounds(&self, bounds: Aabb) -> Vec<StrokeKey> {
        self.0
            .locate_in_envelope_intersecting(rstar::AABB::from_corners(
                [bounds.mins[0], bounds.mins[1]],
                [bounds.maxs[0], bounds.maxs[1]],
            ))
            .map(|object| object.data)
            .collect()
    }

    /// Return the keys that are completely contained in the given bounds.
    pub(crate) fn keys_in_bounds(&self, bounds: Aabb) -> Vec<StrokeKey> {
        self.0
            .locate_in_envelope(rstar::AABB::from_corners(
                [bounds.mins[0], bounds.mins[1]],
                [bounds.maxs[0], bounds.maxs[1]],
            ))
            .map(|object| object.data)
            .collect()
    }

    /// Get containing bounds for the supplied keys.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (StrokeKey, Aabb)> {
        self.0.iter().map(|geom| {
            let bounds = geom.geom();
            let lower = bounds.lower();
            let upper = bounds.upper();
            (
                geom.data,
                Aabb::new(
                    Vector2::new(lower[0], lower[1]),
                    Vector2::new(upper[0], upper[1]),
                ),
            )
        })
    }

    /// Rebuild the entire rtree from the given Vec of (key, bounds).
    pub(crate) fn rebuild_from_vec(&mut self, strokes: Vec<(StrokeKey, Aabb)>) {
        self.1 = strokes.iter().copied().collect();
        let objects = strokes
            .into_iter()
            .map(|(key, bounds)| new_keytree_object(key, bounds))
            .collect();

        self.0 = rstar::RTree::bulk_load(objects);
    }

    ///  Clear the entire tree.
    pub(crate) fn clear(&mut self) {
        *self = Self::default()
    }
}

fn new_keytree_object(key: StrokeKey, bounds: Aabb) -> KeyTreeObject {
    KeyTreeObject::new(
        rstar::primitives::Rectangle::from_corners(
            [bounds.mins[0], bounds.mins[1]],
            [bounds.maxs[0], bounds.maxs[1]],
        ),
        key,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use slotmap::SlotMap;
    use std::time::{Duration, Instant};

    fn square(x: f64) -> Aabb {
        Aabb::new(Vector2::new(x, 0.0), Vector2::new(x + 1.0, 1.0))
    }

    fn keys(count: usize) -> Vec<StrokeKey> {
        let mut slots = SlotMap::<StrokeKey, ()>::with_key();
        (0..count).map(|_| slots.insert(())).collect()
    }

    #[test]
    fn updating_moves_the_key_to_its_new_bounds() {
        let keys = keys(3);
        let mut tree = KeyTree::default();
        for (i, &key) in keys.iter().enumerate() {
            tree.insert_with_key(key, square(i as f64 * 10.0));
        }

        tree.update_with_key(keys[1], square(100.0));

        assert_eq!(
            tree.keys_intersecting_bounds(square(10.0)),
            Vec::<StrokeKey>::new()
        );
        assert_eq!(tree.keys_intersecting_bounds(square(100.0)), vec![keys[1]]);
        assert_eq!(tree.iter().count(), 3);
    }

    #[test]
    fn removing_takes_out_only_that_key() {
        let keys = keys(2);
        let mut tree = KeyTree::default();
        tree.insert_with_key(keys[0], square(0.0));
        tree.insert_with_key(keys[1], square(0.0));

        assert!(tree.remove_with_key(keys[0]).is_some());

        assert_eq!(tree.keys_intersecting_bounds(square(0.0)), vec![keys[1]]);
        assert!(tree.remove_with_key(keys[0]).is_none());
    }

    #[test]
    fn rebuilt_trees_still_update_by_key() {
        let keys = keys(2);
        let mut tree = KeyTree::default();
        tree.rebuild_from_vec(vec![(keys[0], square(0.0)), (keys[1], square(10.0))]);

        tree.update_with_key(keys[0], square(50.0));

        assert_eq!(
            tree.keys_intersecting_bounds(square(0.0)),
            Vec::<StrokeKey>::new()
        );
        assert_eq!(tree.iter().count(), 2);
    }

    /// Loading a notebook updates every stroke once, starting from an empty tree; that must
    /// not grow with the square of the stroke count (28k strokes took two seconds).
    #[test]
    fn updating_every_key_of_a_big_tree_is_quick() {
        let keys = keys(30_000);
        let mut tree = KeyTree::default();
        let start = Instant::now();

        for (i, &key) in keys.iter().enumerate() {
            tree.update_with_key(key, square(i as f64 + 0.5));
        }

        assert!(
            start.elapsed() < Duration::from_millis(300),
            "took {:?}",
            start.elapsed()
        );
        assert_eq!(tree.iter().count(), 30_000);
    }
}
