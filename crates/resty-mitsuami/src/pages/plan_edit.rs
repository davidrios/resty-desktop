//! Making or changing a backup plan (`src/pages/BackupPlanEditPage.tsx`).

use mitsuami::prelude::*;
use resty_core::types::{BackupPlan, ExcludeFile, MAX_PACK_SIZE_MIB, MIN_PACK_SIZE_MIB, PlanWebhook, Repository};

use super::webhook::webhooks_group;
use crate::logic::plan::{
    RetentionFields, merge_tags, needs_full_disk_access, parse_limit, parse_pack_size, patterns_of, sort_paths, unique,
    with_keep_tags,
};
use crate::logic::repo::unique_copy_name;
use crate::state::backend::{call, load};
use crate::state::nav::{Nav, Section};
use crate::ui::{
    RetentionInputs, TextList, add_box, caption, confirm, error_text, form_page, icon_button, icons, labeled, message, number_field,
    pick_files, waiting,
};

/// Common patterns, added or removed together.
const SUGGESTIONS: [(&str, &str, &[&str]); 4] = [
    (
        "Development assets",
        "node_modules, build output, caches, lockfiles",
        &[
            "node_modules/", ".git/", "__pycache__/", "*.pyc", ".venv/", "venv/", "target/", "vendor/", "build/", "dist/", ".next/",
            ".nuxt/", ".gradle/", ".cargo/registry/",
        ],
    ),
    ("System files", ".DS_Store, Thumbs.db, desktop.ini", &[".DS_Store", "Thumbs.db", "desktop.ini", "ehthumbs.db"]),
    ("Log files", "*.log and rotated log variants", &["*.log", "*.log.*", "logs/"]),
    ("Temporary files", "*.tmp, swap files, backups", &["*.tmp", "*.temp", "*.swp", "*.bak", "~*"]),
];

/// What the form opens with.
#[derive(Clone, Default)]
struct Opened {
    plan: Option<BackupPlan>,
    repos: Vec<Repository>,
    /// Retention came from Settings' default.
    from_default: bool,
    /// macOS keeps some folders from restic.
    limited_access: bool,
    problem: Option<String>,
}

pub fn page(id: Option<String>, copy_of: Option<String>) -> impl View {
    let title = match (&id, &copy_of) {
        (Some(_), _) => "Edit Backup Plan",
        (_, Some(_)) => "Duplicate Backup Plan",
        _ => "New Backup Plan",
    };
    let is_new = id.is_none();
    let opened = load(move |c| {
        let (repos, plans) = (c.list_repos()?, c.list_backup_plans()?);
        let limited_access = c.check_full_disk_access().is_ok_and(|a| a.supported && !a.granted);
        let mut opened = Opened { repos, limited_access, ..Opened::default() };
        let Some(source) = id.as_ref().or(copy_of.as_ref()) else {
            (opened.plan, opened.from_default) = new_plan(c, &opened.repos);
            return Ok(opened);
        };
        let Some(mut plan) = plans.iter().find(|p| p.id == *source).cloned() else {
            return Err("Backup plan not found.".into());
        };
        if copy_of.is_some() {
            plan.id = uuid::Uuid::new_v4().to_string();
            plan.name = unique_copy_name(&plan.name, &plans.iter().map(|p| p.name.clone()).collect::<Vec<_>>());
            plan.webhooks.iter_mut().for_each(|w| w.id = uuid::Uuid::new_v4().to_string());
        }
        if !opened.repos.iter().any(|r| r.id == plan.repo_id) {
            plan.repo_id.clear();
            opened.problem = Some("The repository linked to this plan no longer exists. Please select a new one.".into());
        }
        opened.plan = Some(plan);
        Ok(opened)
    });
    form_page(
        title,
        "Define what to back up and which repository to use.",
        (
            message(Color::Error, move || opened.error().unwrap_or_default()),
            Show::new(move || opened.is_ready(), move || form(opened.get_untracked(), is_new))
                .fallback(move || Show::new(move || opened.error().is_none(), || waiting("Loading…"))),
        ),
    )
}

/// A plan with what new ones start with: this app's own folders excluded, so backing up a home
/// folder never takes in the live database, and Settings' default retention. Either failing to
/// load leaves it out, which for retention is the safe side.
fn new_plan(core: &resty_core::Core, repos: &[Repository]) -> (Option<BackupPlan>, bool) {
    let retention = core.get_default_retention().ok().filter(|d| d.enabled);
    let retention = retention.and_then(|d| RetentionFields::of(Some(&d.policy)).parse().ok().flatten());
    let from_default = retention.is_some();
    let plan = BackupPlan {
        id: uuid::Uuid::new_v4().to_string(),
        name: String::new(),
        repo_id: repos.iter().find(|r| !r.read_only).map(|r| r.id.clone()).unwrap_or_default(),
        paths: Vec::new(),
        tags: Vec::new(),
        excludes: core.get_app_data_excludes(),
        exclude_if_present: Vec::new(),
        exclude_caches: false,
        retention,
        limit_upload: None,
        limit_download: None,
        webhooks: Vec::new(),
        pack_size: None,
        exclude_cloud_files: false,
        use_fs_snapshot: false,
        files_from: Vec::new(),
        exclude_files: Vec::new(),
    };
    (Some(plan), from_default)
}

#[derive(Clone, Copy)]
struct Form {
    id: Signal<String>,
    name: Signal<String>,
    repo_id: Signal<String>,
    /// Sources are one or the other: only the kind that shows is saved.
    uses_lists: Signal<bool>,
    paths: Signal<Vec<String>>,
    files_from: Signal<Vec<String>>,
    tags: Signal<Vec<String>>,
    typed_tag: Signal<String>,
    /// Patterns as a list, or as text while `expert`.
    excludes: Signal<Vec<String>>,
    expert: Signal<bool>,
    exclude_text: Signal<String>,
    exclude_files: Signal<Vec<ExcludeFile>>,
    markers: Signal<Vec<String>>,
    exclude_caches: Signal<bool>,
    retention: Signal<RetentionFields>,
    keep_tags: Signal<Vec<String>>,
    typed_keep_tag: Signal<String>,
    limit_upload: Signal<String>,
    limit_download: Signal<String>,
    pack_size: Signal<String>,
    /// Windows only, but kept as they are elsewhere: a plan imported from Windows may go back.
    exclude_cloud_files: Signal<bool>,
    use_fs_snapshot: Signal<bool>,
    webhooks: Signal<Vec<PlanWebhook>>,
}

impl Form {
    fn of(plan: BackupPlan) -> Form {
        let number = |n: Option<u32>| signal(n.map(|n| n.to_string()).unwrap_or_default());
        Form {
            id: signal(plan.id),
            name: signal(plan.name),
            repo_id: signal(plan.repo_id),
            // Both only come from an import, and open on the paths.
            uses_lists: signal(plan.paths.is_empty() && !plan.files_from.is_empty()),
            paths: signal(sort_paths(plan.paths)),
            files_from: signal(sort_paths(plan.files_from)),
            tags: signal(plan.tags),
            typed_tag: signal(String::new()),
            excludes: signal(plan.excludes),
            expert: signal(false),
            exclude_text: signal(String::new()),
            exclude_files: signal(plan.exclude_files),
            markers: signal(plan.exclude_if_present),
            exclude_caches: signal(plan.exclude_caches),
            retention: signal(RetentionFields::of(plan.retention.as_ref())),
            keep_tags: signal(plan.retention.map(|r| r.keep_tags).unwrap_or_default()),
            typed_keep_tag: signal(String::new()),
            limit_upload: number(plan.limit_upload),
            limit_download: number(plan.limit_download),
            pack_size: number(plan.pack_size),
            exclude_cloud_files: signal(plan.exclude_cloud_files),
            use_fs_snapshot: signal(plan.use_fs_snapshot),
            webhooks: signal(plan.webhooks),
        }
    }

    /// The tags to save: one typed and not added yet counts.
    fn all_tags(&self) -> Vec<String> {
        let mut tags = self.tags.get();
        let typed = self.typed_tag.with(|t| t.trim().to_owned());
        if !typed.is_empty() && !tags.contains(&typed) {
            tags.push(typed);
        }
        tags
    }

    /// The plan to save, or the first thing wrong with it.
    fn plan(&self) -> Result<BackupPlan, String> {
        let lists = self.uses_lists.get();
        let (paths, files_from) = if lists { (Vec::new(), self.files_from.get()) } else { (self.paths.get(), Vec::new()) };
        let (name, tags) = (self.name.with(|n| n.trim().to_owned()), self.all_tags());
        let problem = if name.is_empty() {
            "Plan name is required."
        } else if self.repo_id.with(String::is_empty) {
            "Select a target repository."
        } else if !lists && paths.is_empty() {
            "Add at least one source path."
        } else if lists && files_from.is_empty() {
            "Add at least one path-list file."
        } else if lists && tags.is_empty() {
            "Add at least one tag — a plan that uses path-list files needs one so its snapshots can be identified."
        } else {
            ""
        };
        if !problem.is_empty() {
            return Err(problem.into());
        }
        let webhooks = self.webhooks.get();
        // The dialog checks its own; one can still come from an edited import.
        if let Some(bad) = webhooks.iter().find(|w| !super::webhook::is_web_url(&w.url)) {
            return Err(format!("Webhook \"{}\" must start with http:// or https://.", bad.url));
        }
        let keep_tags = merge_tags(&self.keep_tags.get(), &self.typed_keep_tag.get());
        Ok(BackupPlan {
            id: self.id.get(),
            name,
            repo_id: self.repo_id.get(),
            paths,
            retention: with_keep_tags(self.retention.with(RetentionFields::parse)?, keep_tags, &tags)?,
            tags,
            excludes: if self.expert.get() { self.exclude_text.with(|t| patterns_of(t)) } else { self.excludes.get() },
            exclude_if_present: self.markers.get(),
            exclude_caches: self.exclude_caches.get(),
            limit_upload: parse_limit(&self.limit_upload.get())?,
            limit_download: parse_limit(&self.limit_download.get())?,
            webhooks,
            pack_size: parse_pack_size(&self.pack_size.get())?,
            exclude_cloud_files: self.exclude_cloud_files.get(),
            use_fs_snapshot: self.use_fs_snapshot.get(),
            files_from,
            exclude_files: self.exclude_files.get(),
        })
    }
}

fn form(opened: Opened, is_new: bool) -> impl View {
    let nav = use_store::<Nav>();
    let Opened { plan, repos, from_default, limited_access, problem } = opened;
    let form = Form::of(plan.expect("it's loaded"));
    let (error, saving) = (signal(problem.unwrap_or_default()), signal(false));
    let save = move || {
        let plan = match untrack(|| form.plan()) {
            Ok(plan) => plan,
            Err(e) => return error.set(e),
        };
        error.set(String::new());
        saving.set(true);
        spawn_local(async move {
            let result = call(move |c| c.save_backup_plan(plan)).await;
            saving.set(false);
            match result {
                Ok(()) => nav.open_section(Section::Plans),
                Err(e) => error.set(e),
            }
        });
    };
    let delete = move || {
        spawn_local(async move {
            let message = "This only removes the plan definition — existing snapshots are not affected.";
            if confirm(format!("Delete “{}”?", form.name.get_untracked()), message, "Delete").await {
                let id = form.id.get_untracked();
                match call(move |c| c.remove_backup_plan(id)).await {
                    Ok(()) => nav.open_section(Section::Plans),
                    Err(e) => error.set(e),
                }
            }
        });
    };
    Column::new().gap(Spacing::Lg).children((
        labeled("Plan Name", TextInput::new().a11y_label("Plan Name").placeholder("e.g. Daily Documents Backup").bind(form.name)),
        target(form, repos),
        sources(form, limited_access),
        tags(form),
        excludes(form),
        markers(form),
        retention(form, from_default),
        limits(form),
        webhooks_group(form.webhooks),
        error_text(error),
        Row::new().gap(Spacing::Sm).children((
            (!is_new).then(|| Button::new("Delete Plan…").on_click(delete)),
            Row::new().grow(1.0),
            Button::new("Cancel").enabled(move || !saving.get()).on_click(move || nav.open_section(Section::Plans)),
            Button::new(if is_new { "Create Plan" } else { "Save Changes" })
                .role(ButtonRole::Default)
                .enabled(move || !saving.get())
                .on_click(save),
        )),
    ))
}

/// Read-only repositories can't be chosen, but one a plan has already stays, and says why it
/// won't run.
fn target(form: Form, repos: Vec<Repository>) -> impl View {
    let own = form.repo_id.get_untracked();
    let offered: Vec<Repository> = repos.into_iter().filter(|r| !r.read_only || r.id == own).collect();
    let mut names = vec!["Select a repository…".to_owned()];
    names.extend(offered.iter().map(|r| format!("{} — {}{}", r.name, r.path, if r.read_only { " (read-only)" } else { "" })));
    let ids: Vec<String> = offered.iter().map(|r| r.id.clone()).collect();
    let picked = ids.clone();
    let none = offered.is_empty();
    let warning = move || {
        let chosen = form.repo_id.get();
        match offered.iter().find(|r| r.id == chosen) {
            Some(r) if r.read_only => {
                "This plan's repository is marked read-only — backups can't run until you either select a different repository or \
                 clear the read-only flag on Repositories."
                    .into()
            }
            Some(r) if r.append_only => {
                "This repository is on an append-only server, so retention rules can't be applied to it — the server refuses to \
                 delete snapshots. Backups still run; old snapshots are kept."
                    .into()
            }
            _ => String::new(),
        }
    };
    labeled(
        "Target Repository",
        (
            Select::new("Target Repository")
                .options(names)
                .selected(move || form.repo_id.with(|id| ids.iter().position(|i| i == id)).map_or(0, |i| i + 1))
                .on_change(move |i| form.repo_id.set(i.checked_sub(1).map(|i| picked[i].clone()).unwrap_or_default())),
            none.then(|| caption("No repositories configured. Add one first, on Repositories.")),
            message(Color::Warning, warning),
        ),
    )
}

/// A button that adds what's picked to a list of paths.
fn picker(label: &str, folders: bool, into: Signal<Vec<String>>) -> Button {
    Button::new(label).on_click(move || {
        spawn_local(async move {
            let picked = pick_files(folders).await;
            into.update(|paths| *paths = sort_paths(std::mem::take(paths).into_iter().chain(picked).collect()));
        });
    })
}

fn sources(form: Form, limited_access: bool) -> impl View {
    let both = move || {
        let both = form.paths.with(|p| !p.is_empty()) && form.files_from.with(|f| !f.is_empty());
        if both {
            "Source paths and path-list files are both set. Only the kind selected here is kept when you save.".into()
        } else {
            String::new()
        }
    };
    let paths = move || {
        (
            Row::new().gap(Spacing::Sm).children((picker("Add Files…", false, form.paths), picker("Add Folders…", true, form.paths))),
            TextList::new().items(form.paths).empty("No paths selected. Add a file or folder to back up."),
        )
    };
    let lists = move || {
        (
            caption(
                "Text files listing what to back up, one path per line, passed to restic as --files-from. Lines starting with # \
                 are comments and glob patterns are expanded. Use absolute paths inside the file. restic reads it at backup \
                 time, so edits apply to the next run, and a missing file fails the backup.",
            ),
            Row::new().child(picker("Add Files…", false, form.files_from)),
            TextList::new().items(form.files_from).empty("No path-list files. Add a text file listing the paths to back up."),
            message(Color::Warning, move || {
                if form.all_tags().is_empty() {
                    "Plans that use path-list files need at least one tag (below), since their snapshots' paths come from the \
                     list files and can't be matched any other way."
                        .into()
                } else {
                    String::new()
                }
            }),
        )
    };
    let protected = move || {
        let lists = form.uses_lists.get();
        let sources = if lists { form.files_from.get() } else { form.paths.get() };
        limited_access && (sources.iter().any(|p| needs_full_disk_access(p)) || form.exclude_files.with(|f| f.iter().any(|f| needs_full_disk_access(&f.path))))
    };
    Group::new().title("Sources").gap(Spacing::Sm).children((
        RadioGroup::new("Kind of source")
            .options(["Files and folders", "Files that list the paths"])
            .selected(move || Some(usize::from(form.uses_lists.get())))
            .on_change(move |i| form.uses_lists.set(i == 1)),
        message(Color::Warning, both),
        Show::new(form.uses_lists, lists).fallback(paths),
        Show::new(protected, || {
            Column::new().gap(Spacing::Xs).children((
                Text::new(
                    "Full Disk Access may be required. One or more paths (e.g. ~/Library, system directories) are protected by \
                     macOS and cannot be read without it. Go to System Settings → Privacy & Security → Full Disk Access and add \
                     Resty Desktop to avoid permission errors.",
                )
                .color(Color::Warning),
                Row::new().child(Button::new("Open Full Disk Access Settings").on_click(|| {
                    spawn_local(async {
                        let _ = call(|c| c.open_full_disk_access_settings()).await;
                    });
                })),
            ))
        }),
    ))
}

fn tags(form: Form) -> impl View {
    let add = move || {
        form.tags.update(|tags| {
            let typed = form.typed_tag.with_untracked(|t| t.trim().to_owned());
            *tags = unique(std::mem::take(tags).into_iter().chain((!typed.is_empty()).then_some(typed)));
        });
        form.typed_tag.set(String::new());
    };
    Group::new().title("Tags (optional)").gap(Spacing::Sm).children((
        add_box("Tag", "Add tag…", form.typed_tag, add),
        TextList::new().items(form.tags).empty(""),
    ))
}

fn excludes(form: Form) -> impl View {
    let typed = signal(String::new());
    let add = move || {
        let pattern = typed.with_untracked(|t| t.trim().to_owned());
        if !pattern.is_empty() {
            form.excludes.update(|e| *e = unique(std::mem::take(e).into_iter().chain([pattern])));
            typed.set(String::new());
        }
    };
    let switch = move |on: bool| {
        if on {
            form.exclude_text.set(form.excludes.with_untracked(|e| e.join("\n")));
        } else {
            form.excludes.set(unique(form.exclude_text.with_untracked(|t| patterns_of(t))));
        }
        form.expert.set(on);
    };
    let suggestions = move || {
        let toggles = SUGGESTIONS.map(|(name, what, patterns)| {
            let on = move || form.excludes.with(|e| patterns.iter().all(|p| e.iter().any(|x| x == p)));
            Checkbox::new(name).checked(on).tooltip(what).on_change(move |on| {
                form.excludes.update(|e| {
                    if on {
                        *e = unique(std::mem::take(e).into_iter().chain(patterns.iter().map(|p| p.to_string())));
                    } else {
                        e.retain(|x| !patterns.contains(&x.as_str()));
                    }
                });
            })
        });
        Row::new().wrap().gap(Spacing::Md).children(Vec::from(toggles))
    };
    let list = move || {
        (
            caption("Quick suggestions"),
            suggestions(),
            add_box("Exclude pattern", "e.g. *.log or node_modules/", typed, add),
            TextList::new().items(form.excludes).empty("No exclusions. Files and folders matching a pattern added here are skipped."),
        )
    };
    let text = move || {
        (
            caption("One pattern per line — same syntax as .gitignore. Lines starting with # are comments."),
            TextArea::new()
                .a11y_label("Exclude patterns")
                .placeholder("*.log\nnode_modules/\n# ignore temp files\n*.tmp")
                .bind(form.exclude_text)
                .lines(8)
                .text_style(TextStyle::Monospace),
        )
    };
    let add_files = move || {
        spawn_local(async move {
            let picked = pick_files(false).await;
            form.exclude_files.update(|files| {
                for path in picked {
                    if !files.iter().any(|f| f.path == path) {
                        files.push(ExcludeFile { path, ignore_case: false });
                    }
                }
            });
        });
    };
    Group::new().title("Exclude Patterns (optional)").gap(Spacing::Sm).children((
        Checkbox::new("Edit as text").checked(form.expert).on_change(switch),
        Show::new(form.expert, text).fallback(list),
        Text::new("Exclude Pattern Files").weight(FontWeight::Semibold).padding_top(Spacing::Sm),
        caption(
            "Text files of exclude patterns, one per line, with the same syntax (passed as --exclude-file). Applied together with \
             the patterns above. Tick Ignore case to match regardless of capitalization (--iexclude-file).",
        ),
        For::new(move || form.exclude_files.with(|f| f.iter().map(|f| f.path.clone()).collect::<Vec<_>>()), String::clone, move |path| {
            exclude_file(form.exclude_files, path)
        }),
        Row::new().child(Button::new("Add Files…").a11y_label("Add exclude pattern files…").on_click(add_files)),
    ))
}

fn exclude_file(files: Signal<Vec<ExcludeFile>>, path: String) -> impl View {
    let (shown, set, gone) = (path.clone(), path.clone(), path.clone());
    Row::new().gap(Spacing::Sm).align(Align::Center).children((
        Text::new(path.clone())
            .text_style(TextStyle::Monospace)
            .max_lines(1)
            .truncation(Truncation::Middle)
            .tooltip(path.clone())
            .grow(1.0)
            .shrink(1.0)
            .basis(0),
        Checkbox::new("Ignore case")
            .checked(move || files.with(|f| f.iter().any(|f| f.path == shown && f.ignore_case)))
            .on_change(move |on| files.update(|f| f.iter_mut().filter(|f| f.path == set).for_each(|f| f.ignore_case = on))),
        icon_button(icons::remove(), &format!("Remove {path}")).on_click(move || files.update(|f| f.retain(|f| f.path != gone))),
    ))
}

fn markers(form: Form) -> impl View {
    let typed = signal(String::new());
    let add = move || {
        let name = typed.with_untracked(|t| t.trim().to_owned());
        if !name.is_empty() {
            form.markers.update(|m| *m = unique(std::mem::take(m).into_iter().chain([name])));
            typed.set(String::new());
        }
    };
    let wrong = move || {
        let name = typed.with(|t| t.trim().to_owned());
        if name.contains(['/', '\\']) {
            "Marker files are matched by name only — remove the path (e.g. use .nobackup instead of data/.nobackup).".into()
        } else if name.starts_with('#') {
            "Filenames starting with # are ignored, same as a comment in Exclude Patterns.".into()
        } else {
            String::new()
        }
    };
    Group::new().title("Exclude If Present (optional)").gap(Spacing::Sm).children((
        caption(
            "If a directory contains a file with one of these names, its contents are skipped — the marker file itself is still \
             backed up. Useful for marking temporary data (e.g. a .nobackup file) instead of listing every such directory above. \
             Also accepts restic's name:header syntax to match only when the marker file starts with given content.",
        ),
        add_box("Marker file", ".nobackup", typed, add),
        message(Color::Warning, wrong),
        TextList::new().items(form.markers).empty("No marker files."),
        Checkbox::new("Also exclude cache directories (CACHEDIR.TAG)").bind(form.exclude_caches),
    ))
}

fn retention(form: Form, from_default: bool) -> impl View {
    let add = move || {
        form.keep_tags.update(|tags| *tags = merge_tags(tags, &form.typed_keep_tag.get_untracked()));
        form.typed_keep_tag.set(String::new());
    };
    let seeded = move || {
        if from_default && !form.retention.with(RetentionFields::is_blank) {
            "Pre-filled from your default retention policy in Settings. Clear the fields to skip retention.".into()
        } else {
            String::new()
        }
    };
    Group::new().title("Retention Policy (optional)").gap(Spacing::Sm).children((
        caption(
            "After each backup, snapshots outside this policy are forgotten (and pruned, unless the repository defers pruning). \
             Leave all fields blank to skip retention.",
        ),
        RetentionInputs::new().value(form.retention),
        message(Color::SecondaryLabel, seeded),
        Text::new("Always keep snapshots tagged").weight(FontWeight::Semibold).padding_top(Spacing::Sm),
        caption("This policy never removes a snapshot that has any of these tags."),
        add_box("Tag to keep", "Add tag to keep…", form.typed_keep_tag, add),
        TextList::new().items(form.keep_tags).empty(""),
    ))
}

fn limits(form: Form) -> impl View {
    let windows_only = move || {
        let on = [
            form.exclude_cloud_files.get().then_some("skip cloud-only files"),
            form.use_fs_snapshot.get().then_some("VSS snapshot"),
        ];
        let on: Vec<&str> = on.into_iter().flatten().collect();
        if on.is_empty() {
            String::new()
        } else {
            format!(
                "This plan has Windows-only options enabled ({}). They're kept but ignored when backing up on this computer.",
                on.join(", ")
            )
        }
    };
    let windows = cfg!(windows).then(|| {
        Column::new().gap(Spacing::Xs).children((
            Checkbox::new("Skip cloud-only placeholder files, e.g. OneDrive (--exclude-cloud-files)").bind(form.exclude_cloud_files),
            Checkbox::new("Use a Volume Shadow Copy (VSS) snapshot (--use-fs-snapshot)").bind(form.use_fs_snapshot),
            caption("VSS requires running Resty Desktop as Administrator. Without it, restic can't create the snapshot."),
        ))
    });
    let elsewhere = (!cfg!(windows)).then(|| message(Color::SecondaryLabel, windows_only));
    Group::new().title("Limits and Advanced (optional)").gap(Spacing::Sm).children((
        number_field("Upload limit", "KiB/s", form.limit_upload, "—"),
        number_field("Download limit", "KiB/s", form.limit_download, "—"),
        caption("Leave blank for unlimited. Limits only affect remote repositories (S3, SFTP, etc.)."),
        number_field("Pack size", "MiB", form.pack_size, "16"),
        caption(format!(
            "Size of the data files restic writes ({MIN_PACK_SIZE_MIB}–{MAX_PACK_SIZE_MIB}). Larger packs (e.g. 64) mean fewer objects \
             on cloud storage. Leave blank for restic's default (16 MiB). Applies to backups from this plan only — prune and \
             mirror use restic's default."
        )),
        windows,
        elsewhere,
    ))
}
