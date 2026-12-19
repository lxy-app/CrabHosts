//! Read-only IP/hostname matching for local filtering and global Profile search.

use std::net::IpAddr;

use crabhosts_core::HostEntry;

/// The weakest per-term match produced by a query.
///
/// Each term uses its strongest matching field. For a multi-term query, all
/// terms must match, and the weakest term determines the overall rank.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SearchMatch {
    Exact,
    Prefix,
    Substring,
}

/// A globally searchable entry with the context needed to locate and group it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchEntryView {
    pub entry_id: String,
    pub profile_id: String,
    pub profile_name: String,
    pub ip: String,
    /// Every hostname on the entry, including hostnames that did not match.
    pub hostnames: Vec<String>,
    pub comment: String,
    pub entry_enabled: bool,
    pub profile_active: bool,
    pub profile_selected: bool,
    pub match_kind: SearchMatch,
}

/// Matches an entry without consulting or modifying any durable state.
///
/// Matching is ASCII case-insensitive. Whitespace-separated terms are ANDed
/// and may independently match the IP or any hostname; comments are excluded.
/// A complete IP term uses [`IpAddr`] equality, while an IP fragment uses a
/// continuous substring match. Empty or whitespace-only queries match nothing.
pub fn matches_entry_query(entry: &HostEntry, query: &str) -> bool {
    match_entry_query(entry, query).is_some()
}

pub(crate) fn match_entry_query(entry: &HostEntry, query: &str) -> Option<SearchMatch> {
    let terms = query
        .split_whitespace()
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>();
    if terms.is_empty() {
        return None;
    }

    let mut weakest = SearchMatch::Exact;
    for term in terms {
        let mut term_match = match_ip(&entry.ip, &term);
        for hostname in &entry.hostnames {
            term_match = strongest_match(term_match, match_hostname(hostname, &term));
        }
        let term_match = term_match?;
        weakest = weakest.max(term_match);
    }
    Some(weakest)
}

fn match_ip(ip: &str, term: &str) -> Option<SearchMatch> {
    if let Ok(query_ip) = term.parse::<IpAddr>() {
        return (ip.parse::<IpAddr>().ok() == Some(query_ip)).then_some(SearchMatch::Exact);
    }
    if ip.starts_with(term) {
        Some(SearchMatch::Prefix)
    } else if ip.contains(term) {
        Some(SearchMatch::Substring)
    } else {
        None
    }
}

fn match_hostname(hostname: &str, term: &str) -> Option<SearchMatch> {
    if hostname.eq_ignore_ascii_case(term) {
        Some(SearchMatch::Exact)
    } else if hostname
        .get(..term.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(term))
    {
        Some(SearchMatch::Prefix)
    } else if hostname.to_ascii_lowercase().contains(term) {
        Some(SearchMatch::Substring)
    } else {
        None
    }
}

fn strongest_match(
    current: Option<SearchMatch>,
    candidate: Option<SearchMatch>,
) -> Option<SearchMatch> {
    match (current, candidate) {
        (Some(SearchMatch::Exact), _) | (_, Some(SearchMatch::Exact)) => Some(SearchMatch::Exact),
        (Some(SearchMatch::Prefix), _) | (_, Some(SearchMatch::Prefix)) => {
            Some(SearchMatch::Prefix)
        }
        (Some(SearchMatch::Substring), _) | (_, Some(SearchMatch::Substring)) => {
            Some(SearchMatch::Substring)
        }
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use crabhosts_core::{AppPaths, Document, Profile, Storage};

    use super::*;
    use crate::DesktopController;

    fn entry(ip: &str, hostnames: &[&str], enabled: bool, comment: Option<&str>) -> HostEntry {
        HostEntry::new(
            ip,
            hostnames
                .iter()
                .map(|hostname| (*hostname).to_owned())
                .collect(),
            enabled,
            comment.map(str::to_owned),
        )
        .unwrap()
    }

    fn profile(name: &str, entries: Vec<HostEntry>) -> Profile {
        let mut profile = Profile::new(name).unwrap();
        profile.entries = entries;
        profile
    }

    fn controller(profiles: Vec<Profile>) -> (tempfile::TempDir, Storage, DesktopController) {
        let directory = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(
            directory.path().join("config"),
            directory.path().join("hosts"),
        );
        fs::write(&paths.hosts_file, "127.0.0.1 localhost\n").unwrap();
        let storage = Storage::new(paths);
        let mut document = Document::default();
        for profile in profiles {
            document.add_profile(profile).unwrap();
        }
        storage.save(&mut document).unwrap();
        let mut controller = DesktopController::new(storage.clone());
        controller.refresh().unwrap();
        (directory, storage, controller)
    }

    #[test]
    fn matching_is_trimmed_ascii_case_insensitive_and_ands_all_terms() {
        let entry = entry(
            "10.20.30.40",
            &["api.example", "db.local"],
            true,
            Some("unrelated comment"),
        );

        assert!(matches_entry_query(&entry, "  API   30.40\tDB.LO  "));
        assert!(!matches_entry_query(&entry, "api missing"));
        assert!(!matches_entry_query(&entry, "api.example db.local extra"));
    }

    #[test]
    fn complete_ips_use_address_equality_and_fragments_use_substrings() {
        let expanded = entry(
            "2001:0db8:0000:0000:0000:0000:0000:0001",
            &["v6.example"],
            true,
            None,
        );
        assert_eq!(
            match_entry_query(&expanded, "2001:db8::1"),
            Some(SearchMatch::Exact)
        );
        assert_eq!(
            match_entry_query(&expanded, ":DB8:"),
            Some(SearchMatch::Substring)
        );

        let other_ipv4 = entry("110.0.0.1", &["other.example"], true, None);
        assert!(!matches_entry_query(&other_ipv4, "10.0.0.1"));
        assert!(matches_entry_query(&other_ipv4, "0.0.1"));
    }

    #[test]
    fn disabled_entries_match_but_comments_do_not() {
        let disabled = entry(
            "192.0.2.8",
            &["disabled.example"],
            false,
            Some("needle only in comment"),
        );
        assert!(matches_entry_query(&disabled, "DISABLED.EXAMPLE"));
        assert!(!matches_entry_query(&disabled, "needle"));
        assert!(!matches_entry_query(&disabled, "comment"));
    }

    #[test]
    fn global_search_returns_one_complete_result_per_multi_hostname_entry() {
        let multi = entry(
            "192.0.2.20",
            &["api.example", "api.internal", "unmatched.example"],
            false,
            Some("kept as display metadata"),
        );
        let expected_id = multi.id.clone();
        let (_directory, _storage, app) = controller(vec![profile("dev", vec![multi])]);

        let results = app.search_entries("API");
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].entry_id, expected_id);
        assert_eq!(
            results[0].hostnames,
            ["api.example", "api.internal", "unmatched.example"]
        );
        assert_eq!(results[0].comment, "kept as display metadata");
        assert!(!results[0].entry_enabled);
    }

    #[test]
    fn global_results_include_profile_and_entry_context() {
        let first = entry("192.0.2.30", &["one.example"], true, None);
        let second = entry("192.0.2.31", &["two.example"], true, None);
        let first_id = first.id.clone();
        let second_id = second.id.clone();
        let (_directory, _storage, mut app) = controller(vec![
            profile("dev", vec![first]),
            profile("work", vec![second]),
        ]);
        let work_id = app.profile_views()[1].id.clone();
        app.set_profile_active(&work_id, true).unwrap();

        let results = app.search_entries("example");
        assert_eq!(results.len(), 2);
        let dev = results
            .iter()
            .find(|item| item.entry_id == first_id)
            .unwrap();
        assert_eq!(dev.profile_name, "dev");
        assert!(dev.profile_selected);
        assert!(!dev.profile_active);
        assert_eq!(dev.ip, "192.0.2.30");
        let work = results
            .iter()
            .find(|item| item.entry_id == second_id)
            .unwrap();
        assert_eq!(work.profile_id, work_id);
        assert_eq!(work.profile_name, "work");
        assert!(work.profile_active);
        assert!(!work.profile_selected);
    }

    #[test]
    fn global_sorting_prioritizes_match_quality_then_selected_profile() {
        let current_substring = entry("192.0.2.1", &["zz-api-zz.example"], true, None);
        let current_exact = entry("192.0.2.2", &["api"], true, None);
        let current_prefix = entry("192.0.2.3", &["api-current.example"], true, None);
        let other_exact = entry("192.0.2.4", &["API"], true, None);
        let other_prefix = entry("192.0.2.5", &["api-other.example"], true, None);
        let other_substring = entry("192.0.2.6", &["other-api.example"], true, None);
        let ids = [
            current_substring.id.clone(),
            current_exact.id.clone(),
            current_prefix.id.clone(),
            other_exact.id.clone(),
            other_prefix.id.clone(),
            other_substring.id.clone(),
        ];
        let (_directory, _storage, mut app) = controller(vec![
            profile(
                "dev",
                vec![current_substring, current_exact, current_prefix],
            ),
            profile("work", vec![other_exact, other_prefix, other_substring]),
        ]);
        app.select_profile("work").unwrap();

        let results = app.search_entries("api");
        let actual = results
            .iter()
            .map(|result| result.entry_id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            actual,
            [
                ids[3].as_str(), // Exact, selected Profile.
                ids[1].as_str(), // Exact, other Profile.
                ids[4].as_str(), // Prefix, selected Profile.
                ids[2].as_str(), // Prefix, other Profile.
                ids[5].as_str(), // Substring, selected Profile.
                ids[0].as_str(), // Substring, other Profile.
            ]
        );
        assert_eq!(
            results
                .iter()
                .map(|result| result.match_kind)
                .collect::<Vec<_>>(),
            [
                SearchMatch::Exact,
                SearchMatch::Exact,
                SearchMatch::Prefix,
                SearchMatch::Prefix,
                SearchMatch::Substring,
                SearchMatch::Substring,
            ]
        );
    }

    #[test]
    fn multi_term_rank_uses_the_weakest_required_term() {
        let exact = entry("192.0.2.60", &["api", "db"], true, None);
        let prefix = entry("192.0.2.61", &["api", "db-primary"], true, None);
        let substring = entry("192.0.2.62", &["api", "primary-db"], true, None);
        let ids = [exact.id.clone(), prefix.id.clone(), substring.id.clone()];
        let (_directory, _storage, app) =
            controller(vec![profile("dev", vec![substring, prefix, exact])]);

        let results = app.search_entries("api db");
        assert_eq!(
            results
                .iter()
                .map(|result| result.entry_id.as_str())
                .collect::<Vec<_>>(),
            ids.iter().map(String::as_str).collect::<Vec<_>>()
        );
        assert_eq!(
            results
                .iter()
                .map(|result| result.match_kind)
                .collect::<Vec<_>>(),
            [
                SearchMatch::Exact,
                SearchMatch::Prefix,
                SearchMatch::Substring
            ]
        );
    }

    #[test]
    fn equal_rank_results_keep_document_order() {
        let entries = (1..=4)
            .map(|index| {
                entry(
                    &format!("192.0.2.{index}"),
                    &[&format!("api-{index}.example")],
                    true,
                    None,
                )
            })
            .collect::<Vec<_>>();
        let ids = entries
            .iter()
            .map(|entry| entry.id.clone())
            .collect::<Vec<_>>();
        let (_directory, _storage, app) = controller(vec![
            profile("dev", vec![entries[0].clone()]),
            profile("work", vec![entries[1].clone(), entries[2].clone()]),
            profile("personal", vec![entries[3].clone()]),
        ]);

        let results = app.search_entries("api-");
        assert_eq!(
            results
                .iter()
                .map(|result| result.entry_id.as_str())
                .collect::<Vec<_>>(),
            ids.iter().map(String::as_str).collect::<Vec<_>>()
        );
    }

    #[test]
    fn empty_and_no_result_queries_have_explicit_local_and_global_semantics() {
        let entry = entry("192.0.2.40", &["api.example"], true, None);
        let (_directory, _storage, app) = controller(vec![profile("dev", vec![entry])]);

        assert!(app.search_entries("").is_empty());
        assert!(app.search_entries("   ").is_empty());
        assert!(app.search_entries("missing").is_empty());
        assert!(app.filtered_entry_views("missing").is_empty());
        assert_eq!(app.filtered_entry_views(""), app.entry_views());
        assert_eq!(app.filtered_entry_views(" \t "), app.entry_views());
        assert_eq!(app.filtered_entry_views("API").len(), 1);
    }

    #[test]
    fn searches_do_not_modify_profiles_activation_or_system_hosts() {
        let entry = entry("192.0.2.50", &["api.example"], true, None);
        let (_directory, storage, mut app) = controller(vec![profile("dev", vec![entry])]);
        let profile_id = app.profile_views()[0].id.clone();
        app.set_profile_active(&profile_id, true).unwrap();
        let paths = storage.paths().clone();
        let database_before = fs::read(&paths.database_file).unwrap();
        let activation_before = fs::read(&paths.activation_file).unwrap();
        let hosts_before = fs::read(&paths.hosts_file).unwrap();
        let document_before = format!("{:?}", app.document());
        let activation_state_before = app.activation().clone();

        assert_eq!(app.search_entries("api").len(), 1);
        assert_eq!(app.filtered_entry_views("api").len(), 1);
        assert!(app.search_entries("missing").is_empty());
        assert!(app.search_entries("").is_empty());
        assert!(matches_entry_query(
            &app.document().profiles[0].entries[0],
            "api"
        ));

        assert_eq!(fs::read(&paths.database_file).unwrap(), database_before);
        assert_eq!(fs::read(&paths.activation_file).unwrap(), activation_before);
        assert_eq!(fs::read(&paths.hosts_file).unwrap(), hosts_before);
        assert_eq!(format!("{:?}", app.document()), document_before);
        assert_eq!(app.activation(), &activation_state_before);
        assert_eq!(app.selected(), Some("dev"));
    }
}
