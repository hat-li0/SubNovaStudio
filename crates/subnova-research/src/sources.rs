use reqwest::Client;
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::time::Duration;
use subnova_core::{
    validate_external_research_url, CharacterGender, CharacterRole, WorkSourceRef,
};

#[derive(Debug, Clone)]
pub struct ResearchEndpoints {
    pub anilist_url: String,
    pub jikan_base: String,
    pub wiki_en_base: String,
    pub wiki_ar_base: String,
    pub tvmaze_base: String,
}

impl Default for ResearchEndpoints {
    fn default() -> Self {
        Self {
            anilist_url: "https://graphql.anilist.co".to_string(),
            jikan_base: "https://api.jikan.moe/v4".to_string(),
            wiki_en_base: "https://en.wikipedia.org/api/rest_v1".to_string(),
            wiki_ar_base: "https://ar.wikipedia.org/api/rest_v1".to_string(),
            tvmaze_base: "https://api.tvmaze.com".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RawCharacterHint {
    pub source_name: String,
    pub aliases: Vec<String>,
    pub gender: CharacterGender,
    pub role: CharacterRole,
    pub bio: String,
}

#[derive(Debug, Clone, Default)]
pub struct SourceBundle {
    pub canonical_title: String,
    pub arabic_title: String,
    pub aliases: Vec<String>,
    pub synopsis: String,
    pub ar_wiki_extract: String,
    pub cover_url: String,
    pub characters: Vec<RawCharacterHint>,
    pub sources: Vec<WorkSourceRef>,
    pub custom_excerpts: Vec<String>,
}

pub const SOURCE_REQUEST_TIMEOUT: Duration = Duration::from_secs(7);
pub const SOURCES_OVERALL_TIMEOUT: Duration = Duration::from_secs(10);
pub const ANILIST_PAGINATION_TIMEOUT: Duration = Duration::from_secs(20);
const ANILIST_CHARS_PER_PAGE: u32 = 25;

fn build_client() -> Client {
    Client::builder()
        .connect_timeout(Duration::from_secs(4))
        .timeout(SOURCE_REQUEST_TIMEOUT)
        .user_agent("SubNovaStudio/2.0")
        .build()
        .unwrap_or_else(|_| Client::new())
}

fn build_custom_url_client() -> Client {
    Client::builder()
        .connect_timeout(Duration::from_secs(4))
        .timeout(SOURCE_REQUEST_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("SubNovaStudio/2.0")
        .build()
        .unwrap_or_else(|_| Client::new())
}

fn strip_html_tags(raw: &str) -> String {
    let frag = Html::parse_fragment(raw);
    frag.root_element()
        .text()
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub async fn gather_sources(
    query: &str,
    media_type: &str,
    custom_urls: &[String],
    endpoints: &ResearchEndpoints,
) -> SourceBundle {
    let client = build_client();
    let deadline = tokio::time::Instant::now() + SOURCES_OVERALL_TIMEOUT;
    let mut bundle = SourceBundle {
        canonical_title: query.trim().to_string(),
        ..Default::default()
    };

    let (anilist_res, jikan_res, wiki_en_res, wiki_ar_res, tvmaze_res) = tokio::join!(
        fetch_anilist(&client, &endpoints.anilist_url, query, media_type),
        fetch_jikan(&client, &endpoints.jikan_base, query, media_type),
        async {
            tokio::time::timeout(
                SOURCE_REQUEST_TIMEOUT,
                fetch_wikipedia(&client, &endpoints.wiki_en_base, query, "wikipedia_en"),
            )
            .await
            .ok()
            .flatten()
        },
        async {
            tokio::time::timeout(
                SOURCE_REQUEST_TIMEOUT,
                fetch_wikipedia(&client, &endpoints.wiki_ar_base, query, "wikipedia_ar"),
            )
            .await
            .ok()
            .flatten()
        },
        async {
            tokio::time::timeout(
                SOURCE_REQUEST_TIMEOUT,
                fetch_tvmaze(&client, &endpoints.tvmaze_base, query),
            )
            .await
            .ok()
            .flatten()
        },
    );

    if let Some(al) = anilist_res {
        if !al.canonical_title.is_empty() {
            bundle.canonical_title = al.canonical_title;
        }
        if bundle.synopsis.is_empty() {
            bundle.synopsis = al.synopsis;
        }
        if bundle.cover_url.is_empty() {
            bundle.cover_url = al.cover_url;
        }
        for a in al.aliases {
            if !bundle.aliases.contains(&a) {
                bundle.aliases.push(a);
            }
        }
        bundle.characters.extend(al.characters);
        bundle.sources.extend(al.sources);
    }

    if let Some(jk) = jikan_res {
        if bundle.canonical_title == query.trim() && !jk.canonical_title.is_empty() {
            bundle.canonical_title = jk.canonical_title;
        }
        if bundle.synopsis.is_empty() {
            bundle.synopsis = jk.synopsis;
        }
        if bundle.cover_url.is_empty() {
            bundle.cover_url = jk.cover_url;
        }
        for a in jk.aliases {
            if !bundle.aliases.contains(&a) {
                bundle.aliases.push(a);
            }
        }
        if bundle.characters.is_empty() {
            bundle.characters.extend(jk.characters);
        }
        bundle.sources.extend(jk.sources);
    }

    if let Some(we) = wiki_en_res {
        if bundle.synopsis.is_empty() {
            bundle.synopsis = we.synopsis;
        }
        bundle.sources.extend(we.sources);
    }

    if let Some(wa) = wiki_ar_res {
        if !wa.canonical_title.is_empty() {
            bundle.arabic_title = wa.canonical_title;
        }
        bundle.ar_wiki_extract = wa.synopsis;
        bundle.sources.extend(wa.sources);
    }

    if let Some(tv) = tvmaze_res {
        if bundle.synopsis.is_empty() {
            bundle.synopsis = tv.synopsis;
        }
        if bundle.cover_url.is_empty() {
            bundle.cover_url = tv.cover_url;
        }
        if bundle.characters.is_empty() {
            bundle.characters.extend(tv.characters);
        }
        bundle.sources.extend(tv.sources);
    }

    let custom_client = build_custom_url_client();
    for url in custom_urls {
        let rem = deadline.saturating_duration_since(tokio::time::Instant::now());
        if rem.is_zero() {
            break;
        }
        let trimmed = url.trim();
        if trimmed.is_empty() || validate_external_research_url(trimmed).await.is_err() {
            continue;
        }
        let req_timeout = rem.min(SOURCE_REQUEST_TIMEOUT);
        if let Ok(Ok(resp)) = tokio::time::timeout(req_timeout, custom_client.get(trimmed).send()).await {
            if resp.status().is_success() {
                if let Ok(html) = resp.text().await {
                    let doc = Html::parse_document(&html);
                    let title = Selector::parse("title")
                        .ok()
                        .and_then(|sel| doc.select(&sel).next())
                        .map(|el| el.text().collect::<String>().trim().to_string())
                        .unwrap_or_default();
                    let body_text = Selector::parse("p")
                        .ok()
                        .map(|sel| {
                            doc.select(&sel)
                                .take(8)
                                .map(|el| el.text().collect::<String>())
                                .collect::<Vec<_>>()
                                .join(" ")
                        })
                        .unwrap_or_default();
                    if !body_text.trim().is_empty() {
                        bundle
                            .custom_excerpts
                            .push(body_text.chars().take(1200).collect());
                    }
                    bundle.sources.push(WorkSourceRef {
                        provider: "custom_url".to_string(),
                        title,
                        url: trimmed.to_string(),
                        fetched_at: subnova_core::now_unix_secs(),
                    });
                }
            }
        }
    }

    bundle
}

fn parse_rate_limit_remaining(headers: &reqwest::header::HeaderMap) -> Option<u32> {
    headers
        .get("x-ratelimit-remaining")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u32>().ok())
}

fn parse_anilist_character_edges(
    edges: &[serde_json::Value],
    out: &mut Vec<RawCharacterHint>,
    seen: &mut HashSet<String>,
) -> usize {
    let mut added = 0;
    for edge in edges {
        let node = &edge["node"];
        let name = node["name"]["full"].as_str().unwrap_or("").trim();
        if name.is_empty() {
            continue;
        }
        if !seen.insert(name.to_ascii_lowercase()) {
            continue;
        }
        let mut ch_aliases = Vec::new();
        if let Some(alts) = node["name"]["alternative"].as_array() {
            for a in alts {
                if let Some(s) = a.as_str() {
                    if !s.trim().is_empty() {
                        ch_aliases.push(s.trim().to_string());
                    }
                }
            }
        }
        let gender = CharacterGender::normalize(node["gender"].as_str().unwrap_or("unknown"));
        let role = CharacterRole::normalize(edge["role"].as_str().unwrap_or("supporting"));
        let bio = strip_html_tags(node["description"].as_str().unwrap_or(""));
        out.push(RawCharacterHint {
            source_name: name.to_string(),
            aliases: ch_aliases,
            gender,
            role,
            bio,
        });
        added += 1;
    }
    added
}

fn normalize_jikan_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some((last, first)) = trimmed.split_once(',') {
        if !first.contains(',') {
            let l = last.trim();
            let f = first.trim();
            if !l.is_empty() && !f.is_empty() {
                return format!("{f} {l}");
            }
        }
    }
    trimmed.to_string()
}

struct AnilistCharPage {
    edges: Vec<serde_json::Value>,
    has_next_page: bool,
    rate_remaining: Option<u32>,
}

async fn fetch_anilist_characters_page(
    client: &Client,
    url: &str,
    media_id: Option<i64>,
    query: &str,
    gql_type: &str,
    page: u32,
    timeout: Duration,
) -> Option<AnilistCharPage> {
    let (gql, vars) = if let Some(id) = media_id {
        (
            format!(
                r#"
    query ($id: Int, $page: Int) {{
      Media(id: $id) {{
        characters(sort: ROLE, page: $page, perPage: {ANILIST_CHARS_PER_PAGE}) {{
          pageInfo {{ hasNextPage }}
          edges {{
            role
            node {{
              name {{ full native alternative }}
              gender
              description(asHtml: false)
            }}
          }}
        }}
      }}
    }}"#
            ),
            serde_json::json!({ "id": id, "page": page }),
        )
    } else {
        (
            format!(
                r#"
    query ($search: String, $page: Int) {{
      Media(search: $search, type: {gql_type}) {{
        characters(sort: ROLE, page: $page, perPage: {ANILIST_CHARS_PER_PAGE}) {{
          pageInfo {{ hasNextPage }}
          edges {{
            role
            node {{
              name {{ full native alternative }}
              gender
              description(asHtml: false)
            }}
          }}
        }}
      }}
    }}"#
            ),
            serde_json::json!({ "search": query, "page": page }),
        )
    };

    let fut = async {
        let resp = client
            .post(url)
            .json(&serde_json::json!({ "query": gql, "variables": vars }))
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let rate_remaining = parse_rate_limit_remaining(resp.headers());
        let val: serde_json::Value = resp.json().await.ok()?;
        let media = val.get("data")?.get("Media")?;
        if media.is_null() {
            return None;
        }
        let chars_obj = &media["characters"];
        let has_next_page = chars_obj["pageInfo"]["hasNextPage"]
            .as_bool()
            .unwrap_or(false);
        let edges = chars_obj["edges"].as_array().cloned().unwrap_or_default();
        Some(AnilistCharPage {
            edges,
            has_next_page,
            rate_remaining,
        })
    };

    tokio::time::timeout(timeout, fut).await.ok().flatten()
}

#[allow(clippy::too_many_arguments)]
async fn fetch_anilist_page_chunk(
    client: &Client,
    url: &str,
    media_id: Option<i64>,
    query: &str,
    gql_type: &str,
    pages: &[u32],
    timeout: Duration,
) -> Vec<Option<AnilistCharPage>> {
    match pages {
        [] => Vec::new(),
        [p1] => vec![
            fetch_anilist_characters_page(client, url, media_id, query, gql_type, *p1, timeout)
                .await,
        ],
        [p1, p2] => {
            let (r1, r2) = tokio::join!(
                fetch_anilist_characters_page(client, url, media_id, query, gql_type, *p1, timeout),
                fetch_anilist_characters_page(client, url, media_id, query, gql_type, *p2, timeout),
            );
            vec![r1, r2]
        }
        [p1, p2, p3, ..] => {
            let (r1, r2, r3) = tokio::join!(
                fetch_anilist_characters_page(client, url, media_id, query, gql_type, *p1, timeout),
                fetch_anilist_characters_page(client, url, media_id, query, gql_type, *p2, timeout),
                fetch_anilist_characters_page(client, url, media_id, query, gql_type, *p3, timeout),
            );
            vec![r1, r2, r3]
        }
    }
}

async fn fetch_anilist(
    client: &Client,
    url: &str,
    query: &str,
    media_type: &str,
) -> Option<SourceBundle> {
    if !matches!(media_type, "anime" | "manga" | "other") {
        return None;
    }
    let gql_type = if media_type == "manga" {
        "MANGA"
    } else {
        "ANIME"
    };
    let gql = format!(
        r#"
    query ($search: String, $page: Int) {{
      Media(search: $search, type: {gql_type}) {{
        id
        title {{ romaji english native }}
        synonyms
        description(asHtml: false)
        siteUrl
        coverImage {{ large }}
        characters(sort: ROLE, page: $page, perPage: {ANILIST_CHARS_PER_PAGE}) {{
          pageInfo {{ hasNextPage lastPage }}
          edges {{
            role
            node {{
              name {{ full native alternative }}
              gender
              description(asHtml: false)
            }}
          }}
        }}
      }}
    }}"#
    );

    let (rate_remaining_init, val) = tokio::time::timeout(SOURCE_REQUEST_TIMEOUT, async {
        let resp = client
            .post(url)
            .json(&serde_json::json!({
                "query": gql,
                "variables": { "search": query, "page": 1 }
            }))
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let rr = parse_rate_limit_remaining(resp.headers());
        let v: serde_json::Value = resp.json().await.ok()?;
        Some((rr, v))
    })
    .await
    .ok()
    .flatten()?;

    let media = val.get("data")?.get("Media")?;
    if media.is_null() {
        return None;
    }

    let media_id = media["id"].as_i64();
    let title_eng = media["title"]["english"].as_str().unwrap_or("");
    let title_rom = media["title"]["romaji"].as_str().unwrap_or("");
    let canonical = if !title_eng.is_empty() {
        title_eng.to_string()
    } else {
        title_rom.to_string()
    };

    let mut aliases = Vec::new();
    if !title_rom.is_empty() && title_rom != canonical {
        aliases.push(title_rom.to_string());
    }
    if let Some(arr) = media["synonyms"].as_array() {
        for s in arr {
            if let Some(st) = s.as_str() {
                if !st.trim().is_empty() {
                    aliases.push(st.trim().to_string());
                }
            }
        }
    }

    let synopsis = strip_html_tags(media["description"].as_str().unwrap_or(""));
    let cover_url = media["coverImage"]["large"].as_str().unwrap_or("").to_string();
    let site_url = media["siteUrl"].as_str().unwrap_or("").to_string();

    let mut characters = Vec::new();
    let mut seen_chars = HashSet::new();
    if let Some(edges) = media["characters"]["edges"].as_array() {
        parse_anilist_character_edges(edges, &mut characters, &mut seen_chars);
    }

    let mut has_next_page = media["characters"]["pageInfo"]["hasNextPage"]
        .as_bool()
        .unwrap_or(false);
    let last_page = media["characters"]["pageInfo"]["lastPage"]
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .filter(|&n| n >= 2);
    let mut rate_remaining = rate_remaining_init;
    let pag_deadline = tokio::time::Instant::now() + ANILIST_PAGINATION_TIMEOUT;
    let mut page: u32 = 2;

    while has_next_page && rate_remaining.is_none_or(|r| r > 2) {
        let rem = pag_deadline.saturating_duration_since(tokio::time::Instant::now());
        if rem.is_zero() {
            break;
        }
        let req_timeout = rem.min(SOURCE_REQUEST_TIMEOUT);
        let pages: Vec<u32> = if let Some(lp) = last_page {
            if page > lp {
                break;
            }
            (page..=(page + 2).min(lp)).collect()
        } else {
            vec![page]
        };
        let chunk_end = *pages.last().unwrap_or(&page);
        let results = fetch_anilist_page_chunk(
            client,
            url,
            media_id,
            query,
            gql_type,
            &pages,
            req_timeout,
        )
        .await;

        for res in results {
            let Some(page_res) = res else {
                has_next_page = false;
                break;
            };
            if let Some(rr) = page_res.rate_remaining {
                rate_remaining = Some(rate_remaining.map_or(rr, |cur| cur.min(rr)));
            }
            if page_res.edges.is_empty() {
                has_next_page = false;
                break;
            }
            let added = parse_anilist_character_edges(
                &page_res.edges,
                &mut characters,
                &mut seen_chars,
            );
            if added == 0 {
                has_next_page = false;
                break;
            }
            has_next_page = page_res.has_next_page;
            if !has_next_page {
                break;
            }
        }

        page = chunk_end + 1;
    }

    Some(SourceBundle {
        canonical_title: canonical.clone(),
        aliases,
        synopsis,
        cover_url,
        characters,
        sources: vec![WorkSourceRef {
            provider: "anilist".to_string(),
            title: canonical,
            url: site_url,
            fetched_at: subnova_core::now_unix_secs(),
        }],
        ..Default::default()
    })
}

async fn fetch_jikan(
    client: &Client,
    base: &str,
    query: &str,
    media_type: &str,
) -> Option<SourceBundle> {
    if !matches!(media_type, "anime" | "manga" | "other") {
        return None;
    }
    let kind = if media_type == "manga" { "manga" } else { "anime" };
    let url = format!("{base}/{kind}");
    let val: serde_json::Value = tokio::time::timeout(SOURCE_REQUEST_TIMEOUT, async {
        let resp = client
            .get(&url)
            .query(&[("q", query), ("limit", "1")])
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        resp.json().await.ok()
    })
    .await
    .ok()
    .flatten()?;
    let item = val["data"].as_array()?.first()?;
    let title = item["title"].as_str().unwrap_or("").to_string();
    let synopsis = item["synopsis"].as_str().unwrap_or("").to_string();
    let site_url = item["url"].as_str().unwrap_or("").to_string();
    let cover_url = item["images"]["jpg"]["large_image_url"]
        .as_str()
        .unwrap_or("")
        .to_string();

    let mut characters = Vec::new();
    if let Some(mal_id) = item["mal_id"].as_u64() {
        let chars_url = format!("{base}/{kind}/{mal_id}/characters");
        if let Some(chars_val) = tokio::time::timeout(Duration::from_secs(5), async {
            let resp = client.get(&chars_url).send().await.ok()?;
            if !resp.status().is_success() {
                return None;
            }
            resp.json::<serde_json::Value>().await.ok()
        })
        .await
        .ok()
        .flatten()
        {
            if let Some(arr) = chars_val["data"].as_array() {
                let mut seen = HashSet::new();
                for entry in arr {
                    let raw_name = entry["character"]["name"].as_str().unwrap_or("");
                    let name = normalize_jikan_name(raw_name);
                    if name.is_empty() || !seen.insert(name.to_ascii_lowercase()) {
                        continue;
                    }
                    let role = CharacterRole::normalize(
                        entry["role"].as_str().unwrap_or("supporting"),
                    );
                    characters.push(RawCharacterHint {
                        source_name: name,
                        aliases: Vec::new(),
                        gender: CharacterGender::Unknown,
                        role,
                        bio: String::new(),
                    });
                }
            }
        }
    }

    Some(SourceBundle {
        canonical_title: title.clone(),
        synopsis,
        cover_url,
        characters,
        sources: vec![WorkSourceRef {
            provider: "jikan".to_string(),
            title,
            url: site_url,
            fetched_at: subnova_core::now_unix_secs(),
        }],
        ..Default::default()
    })
}

async fn fetch_wikipedia(
    client: &Client,
    base: &str,
    query: &str,
    provider_name: &str,
) -> Option<SourceBundle> {
    let slug = query.trim().replace(' ', "_");
    let url = format!("{base}/page/summary/{slug}");
    let resp = client.get(&url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let val: serde_json::Value = resp.json().await.ok()?;
    let title = val["title"].as_str().unwrap_or("").to_string();
    let extract = val["extract"].as_str().unwrap_or("").to_string();
    let page_url = val["content_urls"]["desktop"]["page"]
        .as_str()
        .unwrap_or("")
        .to_string();
    if extract.is_empty() && title.is_empty() {
        return None;
    }
    Some(SourceBundle {
        canonical_title: title.clone(),
        synopsis: extract,
        sources: vec![WorkSourceRef {
            provider: provider_name.to_string(),
            title,
            url: page_url,
            fetched_at: subnova_core::now_unix_secs(),
        }],
        ..Default::default()
    })
}

async fn fetch_tvmaze(client: &Client, base: &str, query: &str) -> Option<SourceBundle> {
    let url = format!("{base}/singlesearch/shows");
    let resp = client
        .get(&url)
        .query(&[("q", query), ("embed", "cast")])
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let val: serde_json::Value = resp.json().await.ok()?;
    let title = val["name"].as_str().unwrap_or("").to_string();
    let synopsis = strip_html_tags(val["summary"].as_str().unwrap_or(""));
    let site_url = val["url"].as_str().unwrap_or("").to_string();
    let cover_url = val["image"]["original"].as_str().unwrap_or("").to_string();

    let mut characters = Vec::new();
    if let Some(cast) = val["_embedded"]["cast"].as_array() {
        let mut seen = HashSet::new();
        for item in cast {
            let name = item["character"]["name"].as_str().unwrap_or("").trim();
            if name.is_empty() || !seen.insert(name.to_ascii_lowercase()) {
                continue;
            }
            let gender = CharacterGender::normalize(
                item["person"]["gender"].as_str().unwrap_or("unknown"),
            );
            characters.push(RawCharacterHint {
                source_name: name.to_string(),
                aliases: Vec::new(),
                gender,
                role: CharacterRole::Supporting,
                bio: String::new(),
            });
        }
    }

    Some(SourceBundle {
        canonical_title: title.clone(),
        synopsis,
        cover_url,
        characters,
        sources: vec![WorkSourceRef {
            provider: "tvmaze".to_string(),
            title,
            url: site_url,
            fetched_at: subnova_core::now_unix_secs(),
        }],
        ..Default::default()
    })
}
