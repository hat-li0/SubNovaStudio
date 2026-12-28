use crate::models::GlossaryEntry;
use crate::work_models::{CharacterGender, WorkArchiveItem};
use sha1::{Digest, Sha1};
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct CompiledWorkContext {
    pub work_id: String,
    pub canonical_title: String,
    pub world_rules: String,
    pub glossary: Vec<GlossaryEntry>,
    pub signature_hash: String,
}

fn gender_to_opt(g: &CharacterGender) -> Option<String> {
    match g {
        CharacterGender::Male => Some("male".to_string()),
        CharacterGender::Female => Some("female".to_string()),
        CharacterGender::Neutral => Some("neutral".to_string()),
        CharacterGender::Unknown => None,
    }
}

pub fn compile_work_context(
    work: &WorkArchiveItem,
    project_glossary: &[GlossaryEntry],
) -> CompiledWorkContext {
    let mut entries_by_key: HashMap<String, GlossaryEntry> = HashMap::new();

    for ch in &work.characters {
        let term = ch.source_name.trim().to_string();
        let target = if ch.arabic_name.trim().is_empty() {
            term.clone()
        } else {
            ch.arabic_name.trim().to_string()
        };
        if term.is_empty() {
            continue;
        }
        let rel_summary = if ch.relationships.is_empty() {
            None
        } else {
            Some(
                ch.relationships
                    .iter()
                    .map(|r| {
                        if r.address_style.trim().is_empty() {
                            format!("{} ({})", r.target_name, r.relation)
                        } else {
                            format!("{} ({}: {})", r.target_name, r.relation, r.address_style)
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("; "),
            )
        };
        let catchphrases: Vec<HashMap<String, String>> = ch
            .catchphrases
            .iter()
            .map(|cp| {
                let mut m = HashMap::new();
                m.insert("source".to_string(), cp.source.clone());
                m.insert("target".to_string(), cp.target.clone());
                m
            })
            .collect();

        let key = term.to_ascii_lowercase();
        entries_by_key.insert(
            key,
            GlossaryEntry {
                term,
                target,
                notes: if ch.notes.trim().is_empty() {
                    None
                } else {
                    Some(ch.notes.clone())
                },
                gender: gender_to_opt(&ch.gender),
                category: Some("character".to_string()),
                aliases: ch.aliases.clone(),
                speech_style: if ch.speech_style.trim().is_empty() {
                    None
                } else {
                    Some(ch.speech_style.clone())
                },
                formality: Some(format!("{:?}", ch.formality).to_ascii_lowercase()),
                address_rules: if ch.address_rules.trim().is_empty() {
                    None
                } else {
                    Some(ch.address_rules.clone())
                },
                relationships_summary: rel_summary,
                catchphrases,
                is_pinned: ch.is_pinned,
                role: Some(format!("{:?}", ch.role).to_ascii_lowercase()),
                ..Default::default()
            },
        );

        for cp in &ch.catchphrases {
            let cp_src = cp.source.trim();
            let cp_tgt = cp.target.trim();
            if cp_src.is_empty() || cp_tgt.is_empty() {
                continue;
            }
            let cp_key = format!("cp:{}", cp_src.to_ascii_lowercase());
            entries_by_key.insert(
                cp_key,
                GlossaryEntry {
                    term: cp_src.to_string(),
                    target: cp_tgt.to_string(),
                    notes: if cp.notes.trim().is_empty() {
                        Some(format!("Catchphrase of {}", ch.source_name))
                    } else {
                        Some(cp.notes.clone())
                    },
                    category: Some("catchphrase".to_string()),
                    ..Default::default()
                },
            );
        }
    }

    for wt in &work.terms {
        let term = wt.term.trim().to_string();
        let target = wt.target.trim().to_string();
        if term.is_empty() || target.is_empty() {
            continue;
        }
        let key = term.to_ascii_lowercase();
        entries_by_key.insert(
            key,
            GlossaryEntry {
                term,
                target,
                notes: if wt.notes.trim().is_empty() {
                    None
                } else {
                    Some(wt.notes.clone())
                },
                gender: wt.gender.clone(),
                category: Some(format!("{:?}", wt.category).to_ascii_lowercase()),
                plural_term: if wt.plural_term.trim().is_empty() {
                    None
                } else {
                    Some(wt.plural_term.clone())
                },
                plural_target: if wt.plural_target.trim().is_empty() {
                    None
                } else {
                    Some(wt.plural_target.clone())
                },
                forbidden_alternatives: wt.forbidden_alternatives.clone(),
                ..Default::default()
            },
        );
    }

    // Project glossary overrides Work Bible on term collision while preserving Work persona fields
    for pg in project_glossary {
        let term = pg.term.trim();
        let target = pg.target.trim();
        if term.is_empty() || target.is_empty() {
            continue;
        }
        let key = term.to_ascii_lowercase();
        if let Some(existing) = entries_by_key.get_mut(&key) {
            existing.target = target.to_string();
            existing.keep_original = pg.keep_original;
            if let Some(ref n) = pg.notes {
                if !n.trim().is_empty() {
                    existing.notes = Some(n.clone());
                }
            }
            if let Some(ref g) = pg.gender {
                if !g.trim().is_empty() {
                    existing.gender = Some(g.clone());
                }
            }
            if !pg.forbidden_alternatives.is_empty() {
                existing.forbidden_alternatives = pg.forbidden_alternatives.clone();
            }
            if !pg.aliases.is_empty() {
                for alias in &pg.aliases {
                    let trimmed = alias.trim();
                    if !trimmed.is_empty()
                        && !existing
                            .aliases
                            .iter()
                            .any(|e| e.trim().eq_ignore_ascii_case(trimmed))
                    {
                        existing.aliases.push(trimmed.to_string());
                    }
                }
            }
            if existing.category.is_none() {
                existing.category = pg.category.clone();
            }
        } else {
            entries_by_key.insert(key, pg.clone());
        }
    }

    let mut glossary: Vec<GlossaryEntry> = entries_by_key.into_values().collect();
    glossary.sort_by(|a, b| {
        a.term
            .trim()
            .to_ascii_lowercase()
            .cmp(&b.term.trim().to_ascii_lowercase())
            .then_with(|| {
                a.category
                    .as_deref()
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase()
                    .cmp(&b.category.as_deref().unwrap_or("").trim().to_ascii_lowercase())
            })
            .then_with(|| a.target.trim().cmp(b.target.trim()))
    });

    let mut sig_parts = vec![work.id.clone(), work.world_rules.trim().to_string()];
    for g in &glossary {
        let mut forbidden: Vec<&str> = g
            .forbidden_alternatives
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect();
        forbidden.sort();
        sig_parts.push(format!(
            "{}|{}|{}|{}",
            g.term.trim(),
            g.target.trim(),
            g.gender.as_deref().unwrap_or("").trim(),
            forbidden.join(",")
        ));
    }
    let mut hasher = Sha1::new();
    hasher.update(sig_parts.join("\n").as_bytes());
    let hex = format!("{:x}", hasher.finalize());
    let signature_hash = hex.chars().take(12).collect();

    CompiledWorkContext {
        work_id: work.id.clone(),
        canonical_title: work.canonical_title.clone(),
        world_rules: work.world_rules.clone(),
        glossary,
        signature_hash,
    }
}
