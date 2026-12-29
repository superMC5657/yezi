/** Canonical App Id 归一与 `canonicalAppId` 对齐测试。 */
import { describe, expect, it } from 'vitest';
import canonicalUrls from '../../../../tests/fixtures/canonical-repo-urls.json';
import projects from '../../../../tests/fixtures/launchpad-projects.json';
import {
  canonicalAppId,
  normalizeId,
  normalizeIdLowerSet,
  normalizeIdSet,
  parseCanonicalCoord,
  parseGithubRepo,
} from './normalizeId';

it.each(projects)('投稿项目保留完整主机和子组 $url', ({ url, id, host, owner, repo }) => {
  expect(parseCanonicalCoord(url)?.id ?? null).toBe(id);
  if (id) {
    expect(parseCanonicalCoord(id)).toMatchObject({ id, forge_host: host, owner, repo });
    expect(parseCanonicalCoord(url)).toEqual(parseCanonicalCoord(id));
  }
});

it('显式单标签主机和同名公开子组使用不同的项目键', () => {
  expect(parseCanonicalCoord('gitlab:office./team/tool')).toMatchObject({
    id: 'gitlab:office./team/tool', forge_host: 'office', owner: 'team',
  });
  expect(parseCanonicalCoord('https://gitlab.com/office/team/tool')).toMatchObject({
    id: 'gitlab:office/team/tool', forge_host: 'gitlab.com', owner: 'office/team',
  });
});

describe('normalizeId（canonical 深度，与后端 canonical_lookup_id 同值）', () => {
  it('裸 owner/repo 与大小写漂移归一', () => {
    expect(normalizeId('RustDesk/RustDesk')).toBe('rustdesk/rustdesk');
    expect(normalizeId('  Owner/Repo  ')).toBe('owner/repo');
    expect(normalizeId('owner/repo.git')).toBe('owner/repo');
    expect(normalizeId('https://github.com/RustDesk/RustDesk')).toBe('rustdesk/rustdesk');
  });

  it('GitHub 前缀别名折叠为裸 owner/repo（与后端 canonical 同值）', () => {
    expect(normalizeId('gh:Owner/Repo')).toBe('owner/repo');
    expect(normalizeId('github:Owner/Repo')).toBe('owner/repo');
    // id 键与坐标键收敛（enrich merge miss 口径）
    expect(normalizeId('gh:Owner/Repo')).toBe(`${normalizeId('Owner')}/${normalizeId('Repo')}`);
  });

  it('非 GitHub forge 前缀保持带前缀 canonical', () => {
    expect(normalizeId('codeberg:FreeTubeApp/FreeTube')).toBe('codeberg:freetubeapp/freetube');
    expect(normalizeId('cb:O/R')).toBe('codeberg:o/r');
    expect(normalizeId('gitea:O/R')).toBe('gitea:o/r');
    expect(normalizeId('gt:git.example.com/O/R')).toBe('gitea:git.example.com/o/r');
    expect(normalizeId('gl:O/R')).toBe('gitlab:o/r');
  });

  it('完整 URL 宿主判 forge：白名单精确/子域，自建默认 gitea', () => {
    expect(normalizeId('https://codeberg.org/FreeTubeApp/FreeTube')).toBe('codeberg:freetubeapp/freetube');
    expect(normalizeId('https://gitlab.com/o/r')).toBe('gitlab:o/r');
    expect(normalizeId('https://api.github.com/o/r')).toBe('github:api.github.com/o/r');
    expect(normalizeId('https://git.example.com/o/r')).toBe('gitea:git.example.com/o/r');
    expect(normalizeId('https://xx-github.com/o/r')).toBe('gitea:xx-github.com/o/r');
  });

  it.each(canonicalUrls)('只折叠 URL 对应协议的默认端口 $input', ({ input, expected }) => {
    expect(normalizeId(input)).toBe(expected);
    expect(normalizeId(expected)).toBe(expected);
    expect(parseCanonicalCoord(input)?.id).toBe(expected);
  });

  it('不可解析回退小写（total 不断路由，同 canonical_lookup_id）', () => {
    expect(normalizeId('rustdesk')).toBe('rustdesk');
    expect(normalizeId('xyz:owner/repo')).toBe('xyz:owner/repo');
    expect(normalizeId('o/r r')).toBe('o/r r');
    expect(normalizeId('')).toBe('');
    expect(normalizeId('   ')).toBe('');
    expect(normalizeId(42)).toBe('');
    expect(normalizeId(null)).toBe('');
  });

  it('脏坐标段拒绝解析（回退小写，不产出 canonical）', () => {
    expect(normalizeId('o /r')).toBe('o /r');
    expect(normalizeId('o/r\\x')).toBe('o/r\\x');
  });

  it('repo 段 `?`/`#` 截断（后端分支 3 同清洗）', () => {
    expect(normalizeId('o/r?x=1')).toBe('o/r');
    expect(normalizeId('o/r#frag')).toBe('o/r');
  });
});

describe('canonicalAppId（Option 形态，门禁用）', () => {
  it.each([
    'gitea:attacker@internal:8080/o/r', 'https://user:pass@github.com/o/r',
    'https://github.com../o/r', 'https://-git.example.com/o/r',
    'https://example.com:0/o/r', 'https://example.com:65536/o/r',
    'https://example.com:abc/o/r', 'gitea:example.com:/o/r',
    '../..', './foo', 'foo/.', 'foo/..', 'github:../emails', 'codeberg:./repo',
    'o\x00/r', 'o/r\x07', 'o/r\n', 'o@x/r', 'o/r%2f',
  ])('与 Rust 解析器一致拒绝无效坐标 %j', (input) => {
    expect(canonicalAppId(input)).toBeNull();
    expect(parseCanonicalCoord(input)).toBeNull();
  });

  it('可解析返回 canonical，不可解析返回 null', () => {
    expect(canonicalAppId('gh:Owner/Repo')).toBe('owner/repo');
    expect(canonicalAppId('codeberg:O/R')).toBe('codeberg:o/r');
    expect(canonicalAppId('Owner/Repo')).toBe('owner/repo');
    expect(canonicalAppId('xyz:owner/repo')).toBeNull();
    expect(canonicalAppId('rustdesk')).toBeNull();
    expect(canonicalAppId('')).toBeNull();
    expect(canonicalAppId(42)).toBeNull();
  });
});

describe('normalizeIdSet / normalizeIdLowerSet（经 normalizeId 收敛去重）', () => {
  it('同仓异形归一同键去重', () => {
    expect(normalizeIdSet(['Owner/Repo', 'gh:owner/repo', 'o/r', ''])).toEqual([
      'owner/repo',
      'o/r',
    ]);
    expect(normalizeIdLowerSet(['RustDesk/RustDesk', 'rustdesk/rustdesk'])).toEqual(
      new Set(['rustdesk/rustdesk']),
    );
  });
});

describe('parseCanonicalCoord（结构化坐标解析）', () => {
  it('解析 GitHub 裸坐标与 URL、Codeberg、GitLab 及自建带端口 Gitea', () => {
    expect(parseCanonicalCoord('RustDesk/RustDesk')).toEqual({
      id: 'rustdesk/rustdesk',
      forge: 'github',
      forge_host: 'github.com',
      owner: 'rustdesk',
      repo: 'rustdesk',
    });
    expect(parseCanonicalCoord('https://github.com/Owner/Repo')).toEqual({
      id: 'owner/repo',
      forge: 'github',
      forge_host: 'github.com',
      owner: 'owner',
      repo: 'repo',
    });
    expect(parseCanonicalCoord('codeberg:FreeTubeApp/FreeTube')).toEqual({
      id: 'codeberg:freetubeapp/freetube',
      forge: 'codeberg',
      forge_host: 'codeberg.org',
      owner: 'freetubeapp',
      repo: 'freetube',
    });
    expect(parseCanonicalCoord('gitlab:Inkscape/Inkscape')).toEqual({
      id: 'gitlab:inkscape/inkscape',
      forge: 'gitlab',
      forge_host: 'gitlab.com',
      owner: 'inkscape',
      repo: 'inkscape',
    });
    expect(parseCanonicalCoord('gitea:git.example.com:8443/Org/App')).toEqual({
      id: 'gitea:git.example.com:8443/org/app',
      forge: 'gitea',
      forge_host: 'git.example.com:8443',
      owner: 'org',
      repo: 'app',
    });
  });

  it('非法坐标返回 null', () => {
    expect(parseCanonicalCoord('single')).toBeNull();
    expect(parseCanonicalCoord('o/r\\bad')).toBeNull();
    expect(parseCanonicalCoord('xyz:o/r')).toBeNull();
    expect(parseCanonicalCoord('')).toBeNull();
  });
});

describe('parseGithubRepo（与后端 `parse_github_repo` 同一组输入）', () => {
  it.each([
    'RustDesk/rustdesk',
    ' @RustDesk/rustdesk ',
    'github.com/RustDesk/rustdesk',
    'www.github.com/RustDesk/rustdesk',
    'https://github.com/RustDesk/rustdesk.git',
    'https://github.com/RustDesk/rustdesk/releases/tag/1.4',
    'https://github.com/RustDesk/rustdesk?tab=readme-ov-file#install',
  ])('识别 %s', (input) => {
    expect(parseGithubRepo(input)).toMatchObject({
      id: 'rustdesk/rustdesk', owner: 'RustDesk', repo: 'rustdesk',
    });
  });

  it.each(['Acme/MyTool', 'gh:Acme/MyTool', 'https://github.com/Acme/MyTool.git'])('保留 %s 的原始大小写', (input) => {
    expect(parseGithubRepo(input)).toMatchObject({ id: 'acme/mytool', owner: 'Acme', repo: 'MyTool' });
    expect(parseCanonicalCoord(input)).toMatchObject({ id: 'acme/mytool', owner: 'acme', repo: 'mytool' });
  });

  it.each([
    '',
    'rustdesk',
    'rust desk/rustdesk',
    'https://github.com/rustdesk',
    'https://codeberg.org/acme/tool',
    'codeberg:acme/tool',
    'https://gist.github.com/acme/0123',
    'https://github.com.evil.test/acme/tool',
  ])('拒绝「%s」', (input) => {
    expect(parseGithubRepo(input)).toBeNull();
  });
});
