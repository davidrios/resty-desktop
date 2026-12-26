//! The app's icons, by each platform's own names. One meaning, one icon.
//! Functions, because a build with both Linux toolkits picks one as it starts.

use mitsuami::prelude::*;

pub fn repository() -> &'static str {
    platform! {
        macos => "externaldrive", gtk => "drive-harddisk-symbolic", kde => "drive-harddisk", windows => "\u{EDA2}",
    }
}

pub fn plan() -> &'static str {
    platform! {
        macos => "checklist", gtk => "view-list-symbolic", kde => "view-list-details", windows => "\u{E9D5}",
    }
}

pub fn schedule() -> &'static str {
    platform! {
        macos => "clock", gtk => "preferences-system-time-symbolic", kde => "clock", windows => "\u{E823}",
    }
}

pub fn logs() -> &'static str {
    platform! {
        macos => "doc.text", gtk => "text-x-generic-symbolic", kde => "view-history", windows => "\u{E81C}",
    }
}

pub fn settings() -> &'static str {
    platform! {
        macos => "gearshape", gtk => "preferences-system-symbolic", kde => "configure", windows => "\u{E713}",
    }
}

pub fn about() -> &'static str {
    platform! {
        macos => "info.circle", gtk => "help-about-symbolic", kde => "help-about", windows => "\u{E946}",
    }
}

pub fn lock() -> &'static str {
    platform! {
        macos => "lock", gtk => "system-lock-screen-symbolic", kde => "lock", windows => "\u{E72E}",
    }
}

pub fn activity() -> &'static str {
    platform! {
        macos => "waveform.path.ecg", gtk => "system-run-symbolic", kde => "utilities-system-monitor",
        windows => "\u{E9D9}",
    }
}

pub fn back() -> &'static str {
    platform! {
        macos => "chevron.left", gtk => "go-previous-symbolic", kde => "go-previous", windows => "\u{E72B}",
    }
}

pub fn more() -> &'static str {
    platform! {
        macos => "ellipsis.circle", gtk => "view-more-symbolic", kde => "overflow-menu", windows => "\u{E712}",
    }
}

pub fn refresh() -> &'static str {
    platform! {
        macos => "arrow.clockwise", gtk => "view-refresh-symbolic", kde => "view-refresh", windows => "\u{E72C}",
    }
}

pub fn search() -> &'static str {
    platform! {
        macos => "magnifyingglass", gtk => "system-search-symbolic", kde => "search", windows => "\u{E721}",
    }
}

pub fn run() -> &'static str {
    platform! {
        macos => "play", gtk => "media-playback-start-symbolic", kde => "media-playback-start", windows => "\u{E768}",
    }
}

pub fn stop() -> &'static str {
    platform! {
        macos => "stop.fill", gtk => "media-playback-stop-symbolic", kde => "media-playback-stop", windows => "\u{E71A}",
    }
}

pub fn remove() -> &'static str {
    platform! {
        macos => "minus", gtk => "list-remove-symbolic", kde => "list-remove", windows => "\u{E738}",
    }
}

pub fn folder() -> &'static str {
    platform! {
        macos => "folder", gtk => "folder-symbolic", kde => "folder", windows => "\u{E8B7}",
    }
}

pub fn file() -> &'static str {
    platform! {
        macos => "doc", gtk => "text-x-generic-symbolic", kde => "text-x-generic", windows => "\u{E8A5}",
    }
}

pub fn ok() -> &'static str {
    platform! {
        macos => "checkmark.circle", gtk => "object-select-symbolic", kde => "emblem-ok-symbolic", windows => "\u{E930}",
    }
}

pub fn warning() -> &'static str {
    platform! {
        macos => "exclamationmark.triangle", gtk => "dialog-warning-symbolic", kde => "dialog-warning", windows => "\u{E7BA}",
    }
}

pub fn error() -> &'static str {
    platform! {
        macos => "xmark.circle", gtk => "dialog-error-symbolic", kde => "dialog-error", windows => "\u{EA39}",
    }
}

pub fn cancelled() -> &'static str {
    platform! {
        macos => "minus.circle", gtk => "action-unavailable-symbolic", kde => "dialog-cancel", windows => "\u{E711}",
    }
}
