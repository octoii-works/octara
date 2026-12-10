use std::fmt;

use serde::{Deserialize, Serialize};

pub type TaskId = u64;

pub const SEED_TASK_COUNT: usize = 1_200;

macro_rules! options {
    ($name:ident, $count:literal, { $($(#[$attr:meta])* $variant:ident => ($key:literal, $label:literal)),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        pub enum $name {
            $($(#[$attr])* #[serde(rename = $key)] $variant),+
        }

        impl $name {
            pub const ALL: [Self; $count] = [$(Self::$variant),+];

            pub const fn label(self) -> &'static str {
                match self {
                    $(Self::$variant => $label),+
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(match self {
                    $(Self::$variant => $key),+
                })
            }
        }
    };
}

options!(Project, 3, {
    #[default]
    Studio => ("studio", "Studio"),
    Web => ("web", "Web"),
    Desktop => ("desktop", "Desktop"),
});

options!(Priority, 4, {
    Urgent => ("urgent", "Urgent"),
    High => ("high", "High"),
    #[default]
    Normal => ("normal", "Normal"),
    Low => ("low", "Low"),
});

options!(Person, 4, {
    #[default]
    Maya => ("maya", "Maya"),
    Alex => ("alex", "Alex"),
    Jordan => ("jordan", "Jordan"),
    Sam => ("sam", "Sam"),
});

options!(SortOrder, 3, {
    #[default]
    Recent => ("recent", "Recent"),
    Priority => ("priority", "Priority"),
    Title => ("title", "Title"),
});

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subtask {
    pub title: String,
    #[serde(default)]
    pub done: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Task {
    pub id: TaskId,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub project: Project,
    #[serde(default)]
    pub priority: Priority,
    #[serde(default)]
    pub assignee: Person,
    #[serde(default)]
    pub done: bool,
    #[serde(default)]
    pub subscribed: bool,
    #[serde(default)]
    pub weight: f64,
    #[serde(default)]
    pub due: String,
    #[serde(default = "in_current_cycle")]
    pub current_cycle: bool,
    #[serde(default)]
    pub comments: Vec<String>,
    #[serde(default)]
    pub subtasks: Vec<Subtask>,
}

const fn in_current_cycle() -> bool {
    true
}

impl Task {
    pub fn new(id: TaskId, title: String, project: Project, priority: Priority, assignee: Person) -> Self {
        Self {
            id,
            title,
            description: String::new(),
            project,
            priority,
            assignee,
            done: false,
            subscribed: false,
            weight: 0.0,
            due: String::new(),
            current_cycle: in_current_cycle(),
            comments: Vec::new(),
            subtasks: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub sort: SortOrder,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Workspace {
    pub tasks: Vec<Task>,
    #[serde(default)]
    pub preferences: Preferences,
    #[serde(default = "first_task_id")]
    pub next_id: TaskId,
}

const fn first_task_id() -> TaskId {
    1
}

impl Default for Workspace {
    fn default() -> Self {
        let tasks = (0..SEED_TASK_COUNT).map(seed_task).collect();
        Self { tasks, preferences: Preferences::default(), next_id: SEED_TASK_COUNT as TaskId + first_task_id() }
    }
}

fn seed_task(index: usize) -> Task {
    let id = index as TaskId + first_task_id();
    if index == 0 {
        return featured_task(id);
    }

    if let Some(&(title, project, priority, assignee, done, description)) = HIGHLIGHTS.get(index - 1) {
        return Task {
            done,
            description: description.into(),
            due: DUE_DATES[index % DUE_DATES.len()].into(),
            weight: if done { 1.0 } else { 0.25 },
            ..Task::new(id, title.into(), project, priority, assignee)
        };
    }

    let project = Project::ALL[index % Project::ALL.len()];
    let features = match project {
        Project::Studio => &STUDIO_FEATURES,
        Project::Web => &WEB_FEATURES,
        Project::Desktop => &DESKTOP_FEATURES,
    };

    // Stride through all feature/action pairs to vary consecutive task titles.
    let pair = (index / Project::ALL.len() * 137) % (features.len() * ACTIONS.len());
    let feature = features[pair / ACTIONS.len()];
    let (verb, context, acceptance) = ACTIONS[pair % ACTIONS.len()];
    let title = format!("{verb} the {feature}{context}");
    let priority = match index % 10 {
        0 => Priority::Urgent,
        1 | 2 => Priority::High,
        3..=7 => Priority::Normal,
        _ => Priority::Low,
    };
    let assignee = Person::ALL[(index + index / 7) % Person::ALL.len()];
    let done = index % 13 < 4;
    let weights = [0.0, 0.125, 0.25, 0.5, 0.625, 0.75];

    let mut task = Task {
        done,
        description: format!(
            "## What to check\n\n{acceptance}\n\n- Reproduce the scenario with realistic workspace data.\n- Record the outcome in the review for the **{feature}**."
        ),
        subscribed: index.is_multiple_of(5),
        weight: if done { 1.0 } else { weights[(index + index / 5) % weights.len()] },
        due: DUE_DATES[(index + index / 5) % DUE_DATES.len()].into(),
        current_cycle: index % 11 != 10,
        ..Task::new(id, title, project, priority, assignee)
    };

    if index % 8 < 3 {
        task.subtasks = vec![subtask("Capture the starting state", true), subtask("Record the review outcome", done)];
    }
    if index % 5 == 1 {
        task.comments.push(if done {
            format!("{} · The review passed. I added the result to the handoff.", assignee.label())
        } else {
            format!("{} · I have a first pass ready. Please add any edge cases before review.", assignee.label())
        });
    }
    task
}

fn subtask(title: &str, done: bool) -> Subtask {
    Subtask { title: title.into(), done }
}

fn featured_task(id: TaskId) -> Task {
    Task {
        description: concat!(
            "Give the team a clear place to see what’s in flight, who owns it, and what needs a decision. ",
            "Start with the project summary and the next milestone.\n\n",
            "### What to show\n\n",
            "- Put the next milestone above recent activity.\n",
            "- Show the owner and due date beside each task.\n",
            "- Keep the same order when the inspector closes.\n\n",
            "Use **Current cycle** to verify the milestone count.\n\n",
            "```text\nCurrent cycle → Next milestone\n```"
        )
        .into(),
        due: "Dec 8, 2026".into(),
        subscribed: true,
        weight: 0.625,
        comments: vec![
            "Maya · Dec 3: The first pass is ready. I moved the milestone above the activity feed because it was hard to spot.".into(),
            "Alex · Dec 4: The order reads well on desktop. Let’s check that the milestone is still visible in a narrow window.".into(),
        ],
        subtasks: vec![
            subtask("Agree on the information hierarchy", true),
            subtask("Review the narrow layout with Desktop", false),
            subtask("Write the empty state for a new project", false),
        ],
        ..Task::new(id, "Design the project overview".into(), Project::Studio, Priority::High, Person::Maya)
    }
}

const HIGHLIGHTS: &[(&str, Project, Priority, Person, bool, &str)] = &[
    (
        "Build the workspace switcher",
        Project::Web,
        Priority::High,
        Person::Alex,
        false,
        "Show recent workspaces up top and keep the current workspace selected when the menu opens.",
    ),
    (
        "Audit task rows with VoiceOver",
        Project::Desktop,
        Priority::Urgent,
        Person::Jordan,
        false,
        "### VoiceOver pass\n\n- Read the task title, status, and assignee in that order.\n- Check the completion action with the screen curtain on.",
    ),
    (
        "Finalize the empty states",
        Project::Studio,
        Priority::Normal,
        Person::Sam,
        true,
        "Copy and illustrations are approved for **no tasks**, **no results**, and **all done**.",
    ),
    (
        "Restore scroll after opening task details",
        Project::Web,
        Priority::Normal,
        Person::Maya,
        false,
        "## Reproduction\n\nOpen a task halfway down the list. Return to the list and verify the original row is still in view.",
    ),
    (
        "Resolve duplicate notification badges",
        Project::Desktop,
        Priority::High,
        Person::Alex,
        false,
        "The app icon count should include each unread task once when the same update arrives on multiple devices.",
    ),
    (
        "Publish the release review agenda",
        Project::Studio,
        Priority::Low,
        Person::Jordan,
        true,
        "### Agenda\n\n1. Walk through the current milestone.\n2. Confirm launch owners.\n3. Reserve time for open decisions.",
    ),
    (
        "Refresh the keyboard shortcut sheet",
        Project::Web,
        Priority::Low,
        Person::Sam,
        false,
        "List shortcuts by action and show the correct modifier for each platform.",
    ),
    (
        "Check the task composer in a small window",
        Project::Desktop,
        Priority::Normal,
        Person::Maya,
        false,
        "Keep the draft and cursor position when the device changes posture. Check with the keyboard open.",
    ),
    (
        "Review the handoff with support",
        Project::Studio,
        Priority::Normal,
        Person::Alex,
        true,
        "Support has signed off on the notes for sign-in, assigning work, and recovering a draft.",
    ),
    (
        "Clarify the invite expiry message",
        Project::Web,
        Priority::High,
        Person::Jordan,
        false,
        "Tell invitees when the link expired and how to ask the workspace owner for a fresh invitation.",
    ),
];

const DUE_DATES: &[&str] = &[
    "Dec 8, 2026",
    "Dec 9, 2026",
    "Dec 10, 2026",
    "Dec 11, 2026",
    "Dec 14, 2026",
    "Dec 15, 2026",
    "Dec 16, 2026",
    "Dec 17, 2026",
    "Dec 18, 2026",
    "Dec 21, 2026",
];

const STUDIO_FEATURES: [&str; 20] = [
    "review queue",
    "milestone brief",
    "prototype library",
    "asset picker",
    "feedback summary",
    "brand gallery",
    "design handoff",
    "intake form",
    "research library",
    "launch calendar",
    "workspace guide",
    "approval history",
    "review template",
    "project brief",
    "illustration gallery",
    "deliverables board",
    "component catalog",
    "project timeline",
    "editorial calendar",
    "planning board",
];

const WEB_FEATURES: [&str; 20] = [
    "search results",
    "account menu",
    "project dashboard",
    "people directory",
    "filter menu",
    "invite form",
    "task history",
    "activity feed",
    "custom field panel",
    "settings navigation",
    "review inbox",
    "comment editor",
    "status page",
    "saved views menu",
    "workspace home",
    "project picker",
    "task inspector",
    "membership page",
    "help center",
    "notification center",
];

const DESKTOP_FEATURES: [&str; 20] = [
    "quick capture sheet",
    "task detail",
    "workspace sidebar",
    "attachment viewer",
    "inbox list",
    "assignee picker",
    "due date picker",
    "project browser",
    "draft editor",
    "offline banner",
    "sync activity panel",
    "task composer",
    "account settings",
    "project widget",
    "share sheet",
    "checklist editor",
    "today view",
    "comment thread",
    "notification preview",
    "task search",
];

const ACTIONS: &[(&str, &str, &str)] = &[
    ("Review", " with a new account", "Start with a new account and check that it’s clear where to begin."),
    ("Verify", " when the connection drops", "Disconnect mid-session and check that reconnecting recovers the latest changes."),
    ("Test", " with thousands of records", "Populate the workspace with a large dataset. Scroll to the end and back, then note any lag."),
    ("Polish", " in dark mode", "Check contrast in the default appearance and walk through each visible state."),
    ("Check", " at large text sizes", "Increase the text size and keep all names and actions readable without cutting off content."),
    ("Localize", " for right-to-left languages", "Verify the reading order and check how mixed-direction text wraps."),
    ("Update", " for compact layouts", "Verify the layout at narrow widths and check that the primary action stays reachable."),
    ("Tune", " for keyboard navigation", "Check tab order, visible focus, and focus restoration after navigating away."),
    ("Document", " for the support team", "Describe the common actions using the same language people see in the app."),
    ("Verify", " after signing back in", "Sign out, sign back in, and check which state is restored to the workspace."),
    ("Review", " with read-only access", "Use an account that can view the project and check where edit controls appear."),
    ("Test", " across time zones", "Compare the same workspace in two time zones. Check dates around midnight in both."),
    ("Check", " with a screen reader", "Walk through the controls and verify that names, roles, and state changes are announced."),
    ("Measure", " on first launch", "Use a clean session and record the time until the main action becomes available."),
    ("Review", " with long names", "Try realistic long names and check that truncated values are discoverable."),
    ("Polish", " when there’s no activity", "Open a quiet workspace and make the next available action clear."),
    ("Capture", " for the release notes", "Use representative example data and include the steps to reproduce the final state."),
    ("Test", " after a workspace switch", "Switch workspaces during the flow and check that each view shows its own data."),
    ("Verify", " after recovering a draft", "Close and reopen the workspace and check that the restored draft can still be edited."),
    ("Review", " with reduced motion", "Enable reduced motion and check that state changes are easy to follow."),
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn seeded_workspace_is_deterministic_and_useful_for_filtering() {
        let workspace = Workspace::default();
        assert_eq!(workspace, Workspace::default());
        assert_eq!(workspace.tasks.len(), SEED_TASK_COUNT);
        assert_eq!(workspace.next_id, SEED_TASK_COUNT as TaskId + 1);

        let mut titles = HashSet::new();
        for (index, task) in workspace.tasks.iter().enumerate() {
            assert_eq!(task.id, index as TaskId + 1);
            assert!(titles.insert(&task.title), "duplicate title: {}", task.title);
            assert!(!task.description.is_empty());
            assert!((0.0..=1.0).contains(&task.weight));
        }
        let current_count = workspace.tasks.iter().filter(|task| task.current_cycle).count();
        let completed_count = workspace.tasks.iter().filter(|task| task.current_cycle && task.done).count();
        assert!(current_count > 1_000);
        assert!((current_count / 4..current_count * 2 / 5).contains(&completed_count));
        assert!(Project::ALL.iter().all(|project| workspace.tasks.iter().any(|task| task.project == *project)));
        assert!(Priority::ALL.iter().all(|priority| workspace.tasks.iter().any(|task| task.priority == *priority)));
        assert!(Person::ALL.iter().all(|person| workspace.tasks.iter().any(|task| task.assignee == *person)));

        let featured = &workspace.tasks[0];
        assert!(!featured.done);
        assert!(featured.description.contains("### What to show"));
        assert!(featured.description.contains("```text"));
        assert!(featured.description.contains("```text"));
        assert!(!featured.comments.is_empty());
        assert!(featured.subtasks.iter().any(|subtask| subtask.done));
        assert!(featured.subtasks.iter().any(|subtask| !subtask.done));
    }
}
