//! 分享徽章与深链构建工具。

use yezi_core::config::get_project_config;

pub use yezi_core::models::share::{
    ShareBadgeArtifacts, ShareBadgeKind, ShareBadgeLinkTarget, ShareBadgeStyle,
};

pub fn build_share_badge_artifacts(
    id: &str,
    name: &str,
    kind: ShareBadgeKind,
    style: ShareBadgeStyle,
    link_target: ShareBadgeLinkTarget,
    landing_url_override: Option<&str>,
) -> ShareBadgeArtifacts {
    yezi_core::models::share::build_share_badge_artifacts(
        id,
        name,
        kind,
        style,
        link_target,
        landing_url_override,
        &get_project_config().site.web_base_url,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn share_badge_generates_deeplink_markdown_and_escaped_html() {
        let dark = build_share_badge_artifacts(
            "acme/my_app-cli",
            "My [App] & <Demo>",
            ShareBadgeKind::Catalog,
            ShareBadgeStyle::Dark,
            ShareBadgeLinkTarget::Landing,
            None,
        );
        assert_eq!(dark.deep_link_url, "yezi://app/acme/my_app-cli");
        assert!(dark
            .shields_badge_url
            .contains("acme%2Fmy__app--cli-111111?"));
        assert!(dark
            .markdown_snippet
            .starts_with("[![Get My App & <Demo> on YeZi]("));
        assert!(dark.markdown_snippet.contains(&dark.landing_url));
        assert!(dark
            .html_snippet
            .contains("alt=\"Get My [App] &amp; &lt;Demo&gt; on YeZi\""));

        let lp = build_share_badge_artifacts(
            "acme/new-app",
            "NewApp",
            ShareBadgeKind::Launchpad,
            ShareBadgeStyle::Light,
            ShareBadgeLinkTarget::DeepLink,
            None,
        );
        assert_eq!(lp.deep_link_url, "yezi://launchpad/acme/new-app");
        assert!(lp.shields_badge_url.contains("-f4f4f5?"));
        assert!(lp
            .markdown_snippet
            .ends_with("](yezi://launchpad/acme/new-app)"));
    }
}
