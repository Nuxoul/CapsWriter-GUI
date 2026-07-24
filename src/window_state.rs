#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WindowAction {
    Minimize,
    Hide,
}

pub(crate) fn background_action() -> WindowAction {
    WindowAction::Hide
}

pub(crate) fn should_hide_on_close(
    close_requested: bool,
    close_to_background: bool,
    exit_requested: bool,
) -> bool {
    close_requested && close_to_background && !exit_requested
}

#[cfg(test)]
mod tests {
    use super::{WindowAction, background_action, should_hide_on_close};

    #[test]
    fn background_actions_hide_the_window_instead_of_minimizing_it() {
        assert_eq!(background_action(), WindowAction::Hide);
    }

    #[test]
    fn close_to_background_is_not_applied_to_tray_exit() {
        assert!(should_hide_on_close(true, true, false));
        assert!(!should_hide_on_close(true, true, true));
        assert!(!should_hide_on_close(true, false, false));
    }
}
