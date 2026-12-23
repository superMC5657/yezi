//! 入口决定手动刷新是否保留 HTTP 验证器。失败回退与缓存新鲜度独立。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RefreshMode {
    Cached,
    Revalidate,
    Force,
}

#[derive(Clone, Copy)]
pub enum Resource {
    Detail,
    Repository,
    Search,
    Starred,
    Platforms,
    Updates,
    Catalog,
    Launchpad,
    Discussion,
}

impl Resource {
    pub fn mode(self, refresh: bool) -> RefreshMode {
        use RefreshMode::*;
        if !refresh {
            return Cached;
        }
        match self {
            Self::Starred | Self::Platforms | Self::Updates => Revalidate,
            Self::Detail
            | Self::Repository
            | Self::Search
            | Self::Catalog
            | Self::Launchpad
            | Self::Discussion => Force,
        }
    }
}

impl RefreshMode {
    pub fn use_local(self) -> bool {
        self == Self::Cached
    }

    pub fn allow_etag(self) -> bool {
        self != Self::Force
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refresh_contract_for_each_entry_point() {
        use Resource::*;
        for (resource, conditional) in [
            (Detail, false),
            (Repository, false),
            (Search, false),
            (Starred, true),
            (Platforms, true),
            (Updates, true),
            (Catalog, false),
            (Launchpad, false),
            (Discussion, false),
        ] {
            let normal = resource.mode(false);
            assert!(normal.use_local() && normal.allow_etag());
            let explicit = resource.mode(true);
            assert!(!explicit.use_local());
            assert_eq!(explicit.allow_etag(), conditional);
        }
        assert!(RefreshMode::Revalidate.allow_etag());
        assert!(!RefreshMode::Revalidate.use_local());
    }
}
