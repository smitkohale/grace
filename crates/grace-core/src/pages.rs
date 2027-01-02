//! The pages of Grace's window that a notification leads to. Each is a route
//! in `ui/src/App.tsx`.

use crate::incidents::NewIncident;

pub const CONNECTIONS: &str = "/connections";
pub const HOME: &str = "/home";

pub fn project(id: i64) -> String {
    format!("/projects/{id}")
}

pub fn safe_stop(project: i64) -> String {
    format!("/projects/{project}/safe-stop")
}

pub fn handoff(mark: &str) -> String {
    format!("/handoffs/{mark}")
}

pub fn session(id: i64) -> String {
    format!("/sessions/{id}")
}

pub fn problem(id: i64) -> String {
    format!("/problems/{id}")
}

pub fn moment(problem: i64) -> String {
    format!("/problems/{problem}/moment")
}

/// Where the one notification for these leads: to the problem when there's
/// one, or else to the list of them.
pub fn problems(new: &[NewIncident]) -> String {
    match new {
        [one] => problem(one.id),
        _ => "/problems".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_problem_opens_itself_and_several_open_the_list() {
        let new = |id| NewIncident {
            id,
            project: "Maple".into(),
            rule_id: "R1".into(),
            rule_text: "Use pnpm.".into(),
        };
        assert_eq!(problems(&[new(4)]), "/problems/4");
        assert_eq!(problems(&[new(4), new(5)]), "/problems");
    }

    /// A page that the window doesn't know would show nothing.
    #[test]
    fn each_page_is_one_the_window_has() {
        let app = include_str!("../../../ui/src/App.tsx");
        for (page, route) in [
            (CONNECTIONS.to_string(), "/connections"),
            (HOME.to_string(), "/home"),
            (project(1), "/projects/:id"),
            (handoff("1"), "/handoffs/:mark"),
            (session(1), "/sessions/:id"),
            (problems(&[]), "/problems"),
        ] {
            assert!(app.contains(&format!("path=\"{route}\"")), "{route}");
            assert_eq!(page.replace('1', route.rsplit('/').next().unwrap()), route);
        }
        assert!(app.contains("path=\"/problems/:id\""));
        assert_eq!(moment(1), "/problems/1/moment");
        assert!(app.contains("path=\"/problems/:id/moment\""));
        assert_eq!(safe_stop(1), "/projects/1/safe-stop");
        assert!(app.contains("path=\"/projects/:id/safe-stop\""));
    }
}
