//! What this is and who makes it (`src/pages/AboutPage.tsx`).

use mitsuami::prelude::*;

use crate::host::version;
use crate::ui::{caption, form_page};

pub const REPOSITORY_URL: &str = "https://github.com/nraboy/resty-desktop";

/// Buttons that open pages in the browser.
fn links(links: &'static [(&'static str, &'static str)]) -> impl View {
    let link = |(title, url): &(&'static str, &'static str)| {
        let url = *url;
        Button::new(*title).tooltip(url).on_click(move || {
            let opened = launch_url(url);
            spawn_local(async move {
                let _ = opened.await;
            });
        })
    };
    Row::new().gap(Spacing::Sm).wrap().children(links.iter().map(link).collect::<Vec<_>>())
}

pub fn page() -> impl View {
    form_page(
        "About Resty Desktop",
        format!("Version {}, with native controls by mitsuami", version()),
        (
            Group::new().title("The project").gap(Spacing::Sm).children((
                Text::new(
                    "Resty Desktop is a desktop client for the restic backup tool: manage repositories, run and schedule \
                     backups, and browse and restore snapshots without the command line.",
                ),
                Text::new("It's open source, licensed under the MIT License."),
                caption(
                    "Copyright © 2026 Nic Raboy. It comes with no warranty, so verify your backups and test restores.",
                ),
                links(&[
                    ("restic", "https://restic.net"),
                    ("MIT License", "https://github.com/nraboy/resty-desktop/blob/main/LICENSE"),
                ]),
            )),
            Group::new().title("Source code").gap(Spacing::Sm).children((
                Text::new("Get the code, download releases or contribute on GitHub."),
                links(&[
                    ("GitHub repository", REPOSITORY_URL),
                    ("Releases", "https://github.com/nraboy/resty-desktop/releases"),
                    ("Report a problem", "https://github.com/nraboy/resty-desktop/issues"),
                ]),
            )),
            Group::new().title("Maintainer").gap(Spacing::Sm).children((
                Text::new("Nic Raboy"),
                Text::new(
                    "Resty Desktop is free and built in spare time. If you find it valuable, please consider supporting \
                     its development.",
                ),
                links(&[
                    ("GitHub profile", "https://github.com/nraboy"),
                    ("Website", "https://www.nraboy.com"),
                    ("Sponsor on GitHub", "https://github.com/sponsors/nraboy"),
                    ("PayPal", "https://paypal.me/nraboy"),
                ]),
            )),
        ),
    )
}
