use std::{collections::BTreeMap, sync::{Arc, RwLock}};

#[derive(Default)]
struct RepositoryState { next_id: u64, records: BTreeMap<u64, @TYPE@Record> }

#[derive(Clone, Default)]
struct Repository(Arc<RwLock<RepositoryState>>);

impl Repository {
    fn list(&self) -> Result<Vec<@TYPE@Record>, ()> {
        self.0.read().map(|state| state.records.values().cloned().collect()).map_err(|_| ())
    }

    fn get(&self, id: u64) -> Result<Option<@TYPE@Record>, ()> {
        self.0.read().map(|state| state.records.get(&id).cloned()).map_err(|_| ())
    }

    fn create(&self, name: String) -> Result<@TYPE@Record, ()> {
        let mut state = self.0.write().map_err(|_| ())?;
        state.next_id = state.next_id.checked_add(1).ok_or(())?;
        let id = state.next_id;
        let record = @TYPE@Record { id, name };
        state.records.insert(id, record.clone());
        Ok(record)
    }

    fn update(&self, id: u64, name: String) -> Result<Option<@TYPE@Record>, ()> {
        let mut state = self.0.write().map_err(|_| ())?;
        let Some(record) = state.records.get_mut(&id) else { return Ok(None) };
        record.name = name;
        Ok(Some(record.clone()))
    }

    fn delete(&self, id: u64) -> Result<bool, ()> {
        self.0.write().map(|mut state| state.records.remove(&id).is_some()).map_err(|_| ())
    }
}

