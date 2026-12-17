//! Wildcard filters (FreeFileSync style): `*` matches within a component, `?` one char,
//! `**` across directories. Patterns match the relative path (forward slashes).

pub fn normalize_rel(rel: &str) -> String {
    rel.replace('\\', "/").trim_start_matches("./").to_string()
}

fn glob_match(pat: &str, text: &str) -> bool {
    let p: Vec<char> = pat.chars().collect();
    let t: Vec<char> = text.chars().collect();
    fn go(p: &[char], t: &[char]) -> bool {
        if p.is_empty() { return t.is_empty(); }
        match p[0] {
            '*' => {
                if p.len() > 1 && p[1] == '*' {
                    // ** matches anything including '/'
                    if go(&p[2..], t) { return true; }
                    if !t.is_empty() && go(p, &t[1..]) { return true; }
                    false
                } else {
                    if go(&p[1..], t) { return true; }
                    if !t.is_empty() && t[0] != '/' && go(p, &t[1..]) { return true; }
                    false
                }
            }
            '?' => { !t.is_empty() && t[0] != '/' && go(&p[1..], &t[1..]) }
            c => { !t.is_empty() && t[0] == c && go(&p[1..], &t[1..]) }
        }
    }
    go(&p, &t)
}

fn pattern_matches(pat: &str, rel: &str, is_dir: bool) -> bool {
    let pat = pat.replace('\\', "/");
    if let Some(rest) = pat.strip_prefix('/') {
        // anchored
        if glob_match(rest, rel) { return true; }
    } else if !pat.contains('/') {
        // bare name pattern: match any component
        for comp in rel.split('/') {
            if glob_match(&pat, comp) { return true; }
        }
        if is_dir && glob_match(&pat, rel) { return true; }
    } else if glob_match(&pat, rel) || glob_match(&format!("**/{}", pat), rel) {
        return true;
    }
    if is_dir && glob_match(&pat, &format!("{}/", rel)) { return true; }
    false
}

pub fn is_included(include: &[String], exclude: &[String], rel: &str, is_dir: bool) -> bool {
    let rel = normalize_rel(rel);
    if exclude.iter().any(|p| !p.trim().is_empty() && pattern_matches(p.trim(), &rel, is_dir)) {
        return false;
    }
    if include.is_empty() { return true; }
    include.iter().any(|p| !p.trim().is_empty() && pattern_matches(p.trim(), &rel, is_dir))
        || include.iter().any(|p| p.trim() == "*:")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn test_filters() {
        let inc = vec!["*.txt".to_string()];
        let exc = vec!["\\Temp\\".to_string(), "*.bak".to_string()];
        assert!(is_included(&inc, &exc, "a/b.txt", false));
        assert!(!is_included(&inc, &exc, "a/b.log", false));
        assert!(!is_included(&inc, &exc, "a/x.bak.txt", false) == false);
        assert!(!is_included(&[], &exc, "a/x.bak", false));
        assert!(is_included(&[], &exc, "docs/readme.md", false));
        assert!(is_included(&[], &[], "**/x", false));
    }
}
