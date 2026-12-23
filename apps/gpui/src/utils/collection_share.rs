//! 应用合集构建与 Markdown 清单生成。

use crate::i18n::Locale;
use yezi_core::models::AppSummary;

pub const COLLECTION_DEFAULT_PRESELECT: usize = 15;
pub const COLLECTION_WARN_DEEPLINK_LEN: usize = 1900;

pub fn build_collection_markdown(
    title: &str,
    note: &str,
    apps: &[AppSummary],
    deep_link_url: &str,
    locale: Locale,
    fallback_heading: &str,
) -> String {
    yezi_core::models::share::build_collection_markdown(
        title,
        note,
        apps,
        deep_link_url,
        locale == Locale::ZhCn,
        fallback_heading,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use yezi_core::models::AppCore;

    #[test]
    fn collection_markdown_escapes_pipes_and_embeds_valid_deeplink() {
        let app = AppSummary {
            core: AppCore {
                id: "acme/demo".into(),
                name: "Demo | Tool".into(),
                description_en: Some("Fast | reliable".into()),
                owner: "acme".into(),
                repo: "demo".into(),
                icon: String::new(),
                icon_bg: String::new(),
                description: "快速 | 实用".into(),
                stars: 10,
                forks: 1,
                license: "MIT".into(),
                latest_version: "v1.0.0".into(),
                category: "dev".into(),
                category_name: "开发".into(),
                is_verified: true,
                source: None,
                status: None,
                homepage: None,
                forge: None,
                forge_host: None,
                platforms: vec![],
                is_cataloged: Some(true),
                added_at: None,
                released_at: None,
                alternatives: vec![],
            },
        };
        let built = yezi_core::deeplink::build_collection_deeplink(
            "Dev Stack",
            Some("Daily tools"),
            ["acme/demo"],
        );
        let md = build_collection_markdown(
            "Dev Stack",
            "Daily tools",
            &[app],
            &built.url,
            Locale::EnUs,
            "Fallback",
        );
        assert!(md.contains("# Dev Stack"));
        assert!(md.contains("> Daily tools"));
        assert!(md.contains("Demo \\| Tool"));
        assert!(md.contains("Fast \\| reliable"));
        assert!(md.contains(&built.url));
    }
}
