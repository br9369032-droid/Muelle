//! One-shot navigation from the Dock, shared by new and existing Settings windows.

/// Captured by the click, before the shell queue or process startup can lag.
pub fn display_point(args: &[String]) -> Option<(i32, i32)> {
    let value = args
        .iter()
        .find_map(|arg| arg.strip_prefix("--display-point="))?;
    let (x, y) = value.split_once(',')?;
    Some((x.parse().ok()?, y.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn display_point_preserves_signed_physical_coordinates_and_rejects_bad_arguments() {
        assert_eq!(
            display_point(&["--display-point=-1050,-200".into()]),
            Some((-1050, -200))
        );
        for value in [
            "--display-point=10",
            "--display-point=10,20,30",
            "--display-point=2147483648,0",
        ] {
            assert_eq!(display_point(&[value.into()]), None);
        }
    }
}
