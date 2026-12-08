use super::*;
use crate::runtime::WriteCx;

impl ReadCx<'_> {
    pub(super) fn list_structure<K: Eq + Hash + 'static, T: 'static>(&mut self, list: ReadList<K, T>) {
        self.world.ensure_clean(list.id);
        self.track_id(list.data(self.world).structural);
    }

    #[track_caller]
    pub fn len<K: Eq + Hash + 'static, T: 'static>(&mut self, list: impl IntoReadList<K, T>) -> usize {
        let list = list.into_read_list();
        self.list_structure(list);
        list.data(self.world).seq.len()
    }

    #[track_caller]
    pub fn keys<K: Clone + Eq + Hash + 'static, T: 'static>(&mut self, list: impl IntoReadList<K, T>) -> Vec<K> {
        let list = list.into_read_list();
        self.list_structure(list);
        list.data(self.world).seq.to_vec()
    }

    #[track_caller]
    pub fn rank<K: Eq + Hash + 'static, T: 'static>(&mut self, list: impl IntoReadList<K, T>, key: &K) -> Option<usize> {
        let list = list.into_read_list();
        self.list_structure(list);
        list.data(self.world).seq.index_of(key)
    }

    #[track_caller]
    pub fn row<K: Clone + Eq + Hash + 'static, T: 'static>(&mut self, list: impl IntoReadList<K, T>, index: usize) -> Option<K> {
        let list = list.into_read_list();
        self.list_structure(list);
        list.data(self.world).seq.nth(index).cloned()
    }

    #[track_caller]
    pub fn with_row<K: Eq + Hash + 'static, T: 'static, R>(
        &mut self,
        list: impl IntoReadList<K, T>,
        key: &K,
        f: impl FnOnce(Option<&T>) -> R,
    ) -> R {
        let list = list.into_read_list();
        self.world.ensure_clean(list.id);
        if self.observer().is_some() {
            let node = list.row_node(self.world, key);
            self.track_id(node);
        }
        f(list.value(self.world, key))
    }

    #[track_caller]
    pub fn get_row<K: Eq + Hash + 'static, T: Clone + 'static>(&mut self, list: impl IntoReadList<K, T>, key: &K) -> Option<T> {
        self.with_row(list, key, |row| row.cloned())
    }

    /// Borrows a clean list for multiple keyed reads without tracking individual rows.
    #[doc(hidden)]
    pub fn untracked_row_lookup<'a, K: Eq + Hash + 'static, T: 'static>(
        &'a mut self,
        list: ReadList<K, T>,
    ) -> impl Fn(&K) -> Option<&'a T> + use<'a, K, T> {
        self.world.ensure_clean(list.id);
        let world = &*self.world;
        let data = list.data(world);
        move |key| match data.upstream {
            None => data.rows.get(key),
            Some(upstream) if data.seq.contains(key) => upstream.value(world, key),
            Some(_) => None,
        }
    }

    #[track_caller]
    pub fn list_cursor<K: Eq + Hash + 'static, T: 'static>(&mut self, list: impl IntoReadList<K, T>) -> Cursor {
        let list = list.into_read_list();
        self.track_id(list.id);
        list.data(self.world).log.cursor()
    }

    #[track_caller]
    pub fn list_changes<K: Clone + Eq + Hash + 'static, T: 'static>(
        &mut self,
        list: impl IntoReadList<K, T>,
        cursor: &mut Cursor,
    ) -> Changes<ListDelta<K>> {
        let list = list.into_read_list();
        self.track_id(list.id);
        list.data(self.world).log.take(cursor)
    }

    #[track_caller]
    pub fn list_topology_cursor<K: Eq + Hash + 'static, T: 'static>(&mut self, list: impl IntoReadList<K, T>) -> Cursor {
        let list = list.into_read_list();
        self.list_structure(list);
        list.data(self.world).structural_log.cursor()
    }

    #[track_caller]
    pub fn list_topology_changes<K: Clone + Eq + Hash + 'static, T: 'static>(
        &mut self,
        list: impl IntoReadList<K, T>,
        cursor: &mut Cursor,
    ) -> Changes<ListDelta<K>> {
        let list = list.into_read_list();
        self.list_structure(list);
        list.data(self.world).structural_log.take(cursor)
    }
}

impl WriteCx<'_> {
    #[track_caller]
    pub fn len<K: Eq + Hash + 'static, T: 'static>(&mut self, list: impl IntoReadList<K, T>) -> usize {
        ReadCx::new(self.world).len(list)
    }

    #[track_caller]
    pub fn keys<K: Clone + Eq + Hash + 'static, T: 'static>(&mut self, list: impl IntoReadList<K, T>) -> Vec<K> {
        ReadCx::new(self.world).keys(list)
    }

    #[track_caller]
    pub fn get_row<K: Eq + Hash + 'static, T: Clone + 'static>(&mut self, list: impl IntoReadList<K, T>, key: &K) -> Option<T> {
        self.with_row(list, key, |row| row.cloned())
    }

    #[track_caller]
    pub fn with_row<K: Eq + Hash + 'static, T: 'static, R>(
        &mut self,
        list: impl IntoReadList<K, T>,
        key: &K,
        f: impl FnOnce(Option<&T>) -> R,
    ) -> R {
        ReadCx::new(self.world).with_row(list, key, f)
    }

    #[track_caller]
    pub fn insert_row<K: Clone + Eq + Hash + 'static, T: 'static>(&mut self, list: StateList<K, T>, index: usize, key: K, item: T) {
        let list = list.read_only();
        let data = list.data_mut(self.world);
        if data.seq.contains(&key) {
            self.world.report(Diagnostic::new(&codes::DUPLICATE_ROW_KEY, "Cannot insert an existing list key"));
            return;
        }
        data.seq.insert(index, key.clone());
        data.rows.insert(key.clone(), item);
        list.emit(self.world, [ListDelta::Insert(key)]);
        self.world.mark_changed(list.id);
    }

    #[track_caller]
    pub fn push_row<K: Clone + Eq + Hash + 'static, T: 'static>(&mut self, list: StateList<K, T>, key: K, item: T) {
        self.insert_row(list, usize::MAX, key, item);
    }

    #[track_caller]
    pub fn update_row<K: Clone + Eq + Hash + 'static, T: 'static>(&mut self, list: StateList<K, T>, key: &K, f: impl FnOnce(&mut T)) {
        let list = list.read_only();
        if let Some(row) = list.data_mut(self.world).rows.get_mut(key) {
            f(row);
            list.emit(self.world, [ListDelta::Update(key.clone())]);
            self.world.mark_changed(list.id);
        }
    }

    #[track_caller]
    pub fn remove_row<K: Clone + Eq + Hash + 'static, T: 'static>(&mut self, list: StateList<K, T>, key: &K) -> Option<T> {
        let list = list.read_only();
        let data = list.data_mut(self.world);
        let row = data.rows.remove(key)?;
        data.seq.remove(key);
        list.emit(self.world, [ListDelta::Remove(key.clone())]);
        self.world.mark_changed(list.id);
        Some(row)
    }

    #[track_caller]
    pub fn move_row<K: Clone + Eq + Hash + 'static, T: 'static>(&mut self, list: StateList<K, T>, key: &K, to: usize) {
        let list = list.read_only();
        let data = list.data_mut(self.world);
        if data.seq.move_to(key, to) {
            let to = data.seq.index_of(key).expect("moved key exists");
            list.emit(self.world, [ListDelta::Move { key: key.clone(), to }]);
            self.world.mark_changed(list.id);
        }
    }

    #[track_caller]
    pub fn reconcile_list<K: Clone + Eq + Hash + 'static, T: PartialEq + 'static>(&mut self, list: StateList<K, T>, rows: Vec<(K, T)>) {
        let list = list.read_only();
        if list.reconcile(self.world, rows) {
            self.world.mark_changed(list.id);
        }
    }
}
