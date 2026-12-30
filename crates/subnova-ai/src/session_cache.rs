use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use subnova_db::projects_db::is_valid_cache_translation_for_langs;
use subnova_db::Database;
use tokio::sync::{watch, Mutex, RwLock};

type CacheKey = (String, String, String, String);

pub enum InflightClaim {
    Cached(String),
    Leader,
}

#[derive(Clone)]
pub struct SessionTranslationCache {
    db: Database,
    mem: Arc<RwLock<HashMap<CacheKey, String>>>,
    loaded_sessions: Arc<RwLock<HashSet<String>>>,
    inflight: Arc<Mutex<HashMap<CacheKey, watch::Sender<bool>>>>,
}

impl SessionTranslationCache {
    pub fn new(db: Database) -> Self {
        Self {
            db,
            mem: Arc::new(RwLock::new(HashMap::new())),
            loaded_sessions: Arc::new(RwLock::new(HashSet::new())),
            inflight: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn norm_target_lang(target_lang: &str) -> String {
        subnova_core::languages::canonical_lang_id_opt(target_lang)
            .map(str::to_string)
            .unwrap_or_else(|| target_lang.trim().to_ascii_lowercase())
    }

    fn norm_key(
        session_id: &str,
        target_lang: &str,
        model: &str,
        dedup_key: &str,
    ) -> CacheKey {
        (
            session_id.trim().to_string(),
            Self::norm_target_lang(target_lang),
            model.trim().to_ascii_lowercase(),
            dedup_key.to_string(),
        )
    }

    pub fn is_valid_session_cache_value(
        source_text: &str,
        translated_text: &str,
        target_lang: &str,
    ) -> bool {
        let tgt = translated_text.trim();
        if tgt.is_empty() {
            return false;
        }
        let src = source_text.trim();
        if src.chars().any(char::is_alphabetic)
            && (src.eq_ignore_ascii_case(tgt) || src.to_lowercase() == tgt.to_lowercase())
        {
            return false;
        }
        if subnova_core::languages::is_arabic_language(target_lang) {
            return is_valid_cache_translation_for_langs(source_text, tgt, "en", "ar");
        }
        subnova_core::languages::text_matches_target_script(tgt, target_lang)
    }

    pub async fn ensure_loaded(&self, session_id: &str) {
        {
            let loaded = self.loaded_sessions.read().await;
            if loaded.contains(session_id) {
                return;
            }
        }
        let sid = session_id.to_string();
        if let Ok(rows) = self
            .db
            .run_blocking(move |db| db.load_session_cache(&sid))
            .await
        {
            let mut mem = self.mem.write().await;
            for (tl, m, dk, tr) in rows {
                let k = Self::norm_key(session_id, &tl, &m, &dk);
                mem.insert(k, tr);
            }
        }
        let mut loaded = self.loaded_sessions.write().await;
        loaded.insert(session_id.to_string());
    }

    pub async fn get(
        &self,
        session_id: &str,
        target_lang: &str,
        model: &str,
        dedup_key: &str,
    ) -> Option<String> {
        self.ensure_loaded(session_id).await;
        let k = Self::norm_key(session_id, target_lang, model, dedup_key);
        let mem = self.mem.read().await;
        mem.get(&k).cloned()
    }

    pub async fn put(
        &self,
        session_id: &str,
        target_lang: &str,
        model: &str,
        dedup_key: &str,
        source_text: &str,
        translated_text: &str,
    ) -> bool {
        if !Self::is_valid_session_cache_value(source_text, translated_text, target_lang) {
            return false;
        }
        let k = Self::norm_key(session_id, target_lang, model, dedup_key);
        {
            let mut mem = self.mem.write().await;
            mem.insert(k.clone(), translated_text.to_string());
        }
        let k_db = k.clone();
        let src_owned = source_text.to_string();
        let tr_owned = translated_text.to_string();
        let _ = self
            .db
            .run_blocking(move |db| {
                db.upsert_session_cache_entry(
                    &k_db.0,
                    &k_db.1,
                    &k_db.2,
                    &k_db.3,
                    &src_owned,
                    &tr_owned,
                )
            })
            .await;
        true
    }

    pub async fn put_many(
        &self,
        session_id: &str,
        target_lang: &str,
        model: &str,
        entries: &[(String, String, String)],
    ) -> usize {
        if entries.is_empty() {
            return 0;
        }
        let sid = session_id.trim().to_string();
        let tl = Self::norm_target_lang(target_lang);
        let m = model.trim().to_ascii_lowercase();
        let mut valid_rows: Vec<(String, String, String, String, String, String)> =
            Vec::with_capacity(entries.len());
        let mut mem_entries: Vec<(CacheKey, String)> = Vec::with_capacity(entries.len());

        for (dedup_key, source_text, translated_text) in entries {
            if !Self::is_valid_session_cache_value(source_text, translated_text, target_lang) {
                continue;
            }
            let k = (sid.clone(), tl.clone(), m.clone(), dedup_key.clone());
            mem_entries.push((k, translated_text.clone()));
            valid_rows.push((
                sid.clone(),
                tl.clone(),
                m.clone(),
                dedup_key.clone(),
                source_text.clone(),
                translated_text.clone(),
            ));
        }

        if valid_rows.is_empty() {
            return 0;
        }
        {
            let mut mem = self.mem.write().await;
            for (k, tr) in mem_entries {
                mem.insert(k, tr);
            }
        }
        let count = valid_rows.len();
        let _ = self
            .db
            .run_blocking(move |db| db.upsert_session_cache_entries(&valid_rows))
            .await;
        count
    }

    pub async fn wait_or_claim_inflight(
        &self,
        session_id: &str,
        target_lang: &str,
        model: &str,
        dedup_key: &str,
    ) -> InflightClaim {
        self.ensure_loaded(session_id).await;
        let k = Self::norm_key(session_id, target_lang, model, dedup_key);

        loop {
            let maybe_rx = {
                let mut inf = self.inflight.lock().await;
                {
                    let mem = self.mem.read().await;
                    if let Some(val) = mem.get(&k) {
                        return InflightClaim::Cached(val.clone());
                    }
                }
                if let Some(tx) = inf.get(&k) {
                    Some(tx.subscribe())
                } else {
                    let (tx, _rx) = watch::channel(false);
                    inf.insert(k.clone(), tx);
                    None
                }
            };

            match maybe_rx {
                None => return InflightClaim::Leader,
                Some(mut rx) => {
                    let _ = rx.wait_for(|&done| done).await;
                }
            }
        }
    }

    pub async fn release_inflight(
        &self,
        session_id: &str,
        target_lang: &str,
        model: &str,
        dedup_key: &str,
    ) {
        let k = Self::norm_key(session_id, target_lang, model, dedup_key);
        let mut inf = self.inflight.lock().await;
        if let Some(tx) = inf.remove(&k) {
            let _ = tx.send(true);
        }
    }

    pub async fn count_session(&self, session_id: &str) -> usize {
        let sid = session_id.to_string();
        self.db
            .run_blocking(move |db| db.count_session_cache(&sid))
            .await
            .unwrap_or(0)
    }

    pub async fn clear_session(&self, session_id: &str) -> usize {
        {
            let mut mem = self.mem.write().await;
            mem.retain(|k, _| k.0 != session_id);
        }
        {
            let mut loaded = self.loaded_sessions.write().await;
            loaded.remove(session_id);
        }
        {
            let mut inf = self.inflight.lock().await;
            let removed: Vec<watch::Sender<bool>> = inf
                .iter()
                .filter(|(k, _)| k.0 == session_id)
                .map(|(_, tx)| tx.clone())
                .collect();
            inf.retain(|k, _| k.0 != session_id);
            for tx in removed {
                let _ = tx.send(true);
            }
        }
        let sid = session_id.to_string();
        self.db
            .run_blocking(move |db| db.clear_session_cache(&sid))
            .await
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn norm_key_canonicalizes_target_lang_and_preserves_custom_strings() {
        assert_eq!(
            SessionTranslationCache::norm_key("s1", "Arabic", "m1", "k1"),
            SessionTranslationCache::norm_key("s1", "ar", "m1", "k1")
        );
        assert_eq!(
            SessionTranslationCache::norm_key("s1", "Spanish", "m1", "k1"),
            SessionTranslationCache::norm_key("s1", "es", "m1", "k1")
        );
        assert_eq!(
            SessionTranslationCache::norm_key("s1", "CustomDialect", "m1", "k1").1,
            "customdialect"
        );
    }

    #[test]
    fn is_valid_session_cache_value_rejects_verbatim_echo_and_wrong_script() {
        assert!(!SessionTranslationCache::is_valid_session_cache_value(
            "Hello world",
            "hello world",
            "es"
        ));
        assert!(!SessionTranslationCache::is_valid_session_cache_value(
            "Привет мир",
            "привет мир",
            "ru"
        ));
        assert!(SessionTranslationCache::is_valid_session_cache_value(
            "Hello world",
            "¡Hola mundo!",
            "es"
        ));
        assert!(!SessionTranslationCache::is_valid_session_cache_value(
            "Hello world",
            "Bonjour le monde",
            "ja"
        ));
        assert!(SessionTranslationCache::is_valid_session_cache_value(
            "Hello world",
            "こんにちは世界",
            "ja"
        ));
    }
}
