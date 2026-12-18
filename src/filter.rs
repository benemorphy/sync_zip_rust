//! Wildcard filters (FreeFileSync style): `*` matches within a component, `?` one char,
//! `**` across directories. Patterns match the relative path (forward slashes).

pub fn normalize_rel(rel: &str) -> String {
    rel.replace('\\', "/").trim_start_matches("./").to_string()
}

fn glob_match(pat: &str, text: &str) -> bool {
    let p: Vec<char> = pat.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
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
    let anchored = pat.starts_with('/');
    let raw = pat.replace('\\', "/");
    let p = raw.trim_start_matches('/').to_string();
    if p.is_empty() { return false; }
    if p.ends_with('/') {
        // directory pattern (e.g. \\SubFolder\\ or /docs/): matches the dir and everything below it
        let d = p.trim_end_matches('/').to_lowercase();
        if d.is_empty() { return true; }
        let prefix = format!("{}/", d);
        if rel == d || rel.starts_with(&prefix) { return true; }
        if !anchored {
            let comps: Vec<&str> = rel.split('/').collect();
            let dcomps: Vec<&str> = d.split('/').collect();
            for start in 0..comps.len() {
                if start + dcomps.len() <= comps.len()
                    && (0..dcomps.len()).all(|k| glob_match(dcomps[k], comps[start + k]))
                    && (start + dcomps.len() < comps.len() || is_dir || rel.ends_with(&d)) {
                    return true;
                }
            }
        }
        return false;
    }
    if anchored {
        return glob_match(&p, rel) || (is_dir && glob_match(&p, &format!("{}/", rel)));
    }
    if !p.contains('/') {
        // bare name pattern: match any component
        for comp in rel.split('/') {
            if glob_match(&p, comp) { return true; }
        }
        if is_dir && glob_match(&p, rel) { return true; }
    } else if glob_match(&p, rel) || glob_match(&format!("**/{}", p), rel) {
        return true;
    }
    if is_dir && glob_match(&p, &format!("{}/", rel)) { return true; }
    false
}

pub fn is_included(include: &[String], exclude: &[String], rel: &str, is_dir: bool) -> bool {
    let rel = normalize_rel(rel).to_lowercase();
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
        // directory-style patterns
        let exc2 = vec!["\\SubFolder\\".to_string(), "*.tmp".to_string()];
        assert!(!is_included(&[], &exc2, "SubFolder/a.txt", false));
        assert!(!is_included(&[], &exc2, "SubFolder/deep/b.txt", false));
        assert!(is_included(&[], &exc2, "docs/SubFolder/a.txt", false) == false);
        assert!(!is_included(&[], &exc2, "docs/SubFolder/a.txt", false));
        assert!(is_included(&[], &exc2, "SubFolder2/a.txt", false));
        assert!(!is_included(&[], &exc2, "x/skip.tmp", false));
        // case-insensitive
        assert!(!is_included(&[], &vec!["*.tmp".to_string()], "B.TMP", false));
        assert!(!is_included(&[], &vec!["\\subfolder\\".to_string()], "SUBFOLDER/a.txt", false));
    }
}
