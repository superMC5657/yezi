use super::*;
mod snapshots;
use ring::signature::{Ed25519KeyPair, KeyPair};

const SOURCE: &str = "http://127.0.0.1:9876/index.json";
const NOW: u64 = 1_800_000_000;

fn keypair() -> Ed25519KeyPair {
    let document = Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new()).unwrap();
    Ed25519KeyPair::from_pkcs8(document.as_ref()).unwrap()
}
fn public(key: &Ed25519KeyPair) -> String {
    hex::encode(key.public_key().as_ref())
}
fn envelope(key: &Ed25519KeyPair, index: &Value) -> Vec<u8> {
    let payload = index.to_string();
    let signature = key.sign(&[b"yezi-index-v1\0", payload.as_bytes()].concat());
    encode(&json!({"payload":payload,"signature":hex::encode(signature.as_ref())}))
}
fn release(key: &Ed25519KeyPair, raw: &Value, file: &[u8]) -> Value {
    let hash = digest(file);
    let signature =
        key.sign(&[b"yezi-package-v1\0", hex::decode(&hash).unwrap().as_slice()].concat());
    let requires = if raw["api"] == 1 {
        json!(["content.readme", "result.markdown", "result.text"])
    } else {
        raw["requires"].clone()
    };
    json!({
        "record":{
          "publisher":raw["publisher"],"official":false,"id":raw["id"],"version":raw["version"],
          "api":raw["api"],"requires":requires,"manifest":raw,"bytes":file.len(),"sha256":hash,
          "path":format!("{hash}.zip"),"history":[],"summary":"公开内容工具","summary_en":"Public tools","icon":"package"
        },
        "listed":true,"app":">=0.4.2, <1.0.0","notes":"Release notes",
        "target":"windows-x86_64","mode":"shared-bun","reviewed":true,
        "key":public(key),"signature":hex::encode(signature.as_ref())
    })
}
struct Market {
    root: Ed25519KeyPair,
    author: Ed25519KeyPair,
    official: Ed25519KeyPair,
    doc: Value,
    dir: tempfile::TempDir,
}
impl Market {
    fn new() -> Self {
        let author = keypair();
        let doc = json!({"format":1,"source":SOURCE,"sequence":1,"issued":NOW,"expires":NOW+3600,
            "publishers":[{"publisher":"Example","keys":[{"public":public(&author),"since":1}],"ids":[]}],
            "packages":[],"revocations":[]});
        Self {
            root: keypair(),
            author,
            official: keypair(),
            doc,
            dir: tempfile::tempdir().unwrap(),
        }
    }
    fn publish(&mut self, raw: Value) {
        let bytes = zip(&raw.to_string());
        self.submit(raw, &bytes);
    }
    fn submit(&mut self, raw: Value, bytes: &[u8]) {
        let mut item = release(&self.author, &raw, bytes);
        item["published"] = self.doc["sequence"].clone();
        fs::write(
            self.dir
                .path()
                .join(item["record"]["path"].as_str().unwrap()),
            bytes,
        )
        .unwrap();
        let ids = self.doc["publishers"][0]["ids"].as_array_mut().unwrap();
        if !ids.contains(&raw["id"]) {
            ids.push(raw["id"].clone());
        }
        self.doc["packages"].as_array_mut().unwrap().push(item);
    }
    fn policy(&self) -> Policy {
        Policy::default()
            .isolated_market(SOURCE, &public(&self.root), &public(&self.official))
            .unwrap()
    }
    fn signed(&self) -> Vec<u8> {
        envelope(&self.root, &self.doc)
    }
    fn audit(&self) -> Result<Vec<Package>> {
        self.check(&self.signed(), None)
    }
    fn check(&self, bytes: &[u8], previous: Option<&[u8]>) -> Result<Vec<Package>> {
        self.policy().review_market(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/plugins"),
            self.dir.path(),
            bytes,
            previous,
            NOW,
        )
    }
}
fn echo() -> Value {
    let mut raw: Value = serde_json::from_str(VALID).unwrap();
    raw["publisher"] = json!("Example");
    raw["purpose"] = json!("Read public README");
    raw["forwarding"] = json!(false);
    raw["paid"] = json!(false);
    raw
}
fn compare() -> Value {
    serde_json::from_str(SELECTION_V2).unwrap()
}

#[test]
fn author_and_maintainer_sign_the_exact_reviewed_archive_and_index() {
    let mut market = Market::new();
    let mut legacy = echo();
    legacy["purpose_en"] = json!("Read the public README");
    legacy["requires"] = json!([]);
    market.publish(legacy);
    market.publish(compare());
    let checked = market.audit().unwrap();
    assert_eq!(checked.len(), 2);
    assert_eq!(
        checked[0]
            .manifest
            .capabilities()
            .into_iter()
            .collect::<Vec<_>>(),
        ["content.readme", "result.markdown", "result.text"]
    );
    assert_eq!(checked[1].manifest.api, 2);
    assert!(market
        .check(&envelope(&market.author, &market.doc), None)
        .is_err());
    let mut signed: Value = serde_json::from_slice(&market.signed()).unwrap();
    signed["payload"] = json!(format!("{} ", market.doc));
    assert!(market.check(&encode(&signed), None).is_err());
    let path = market.doc["packages"][0]["record"]["path"]
        .as_str()
        .unwrap();
    fs::write(market.dir.path().join(path), zip(VALID)).unwrap();
    assert!(market.audit().is_err());
}

#[test]
fn signed_claims_cannot_hide_permissions_overwrite_an_owner_or_change_download_location() {
    let mut market = Market::new();
    market.publish(compare());
    let index = market.doc.clone();
    for (field, value) in [
        ("/packages/0/record/official", json!(true)),
        ("/packages/0/record/publisher", json!("YeZi")),
        (
            "/packages/0/record/manifest/commands/0/input/fields",
            json!(["license"]),
        ),
        ("/packages/0/record/api", json!(1)),
        ("/packages/0/record/requires", json!(["catalog.selection"])),
        (
            "/packages/0/record/path",
            json!("https://other.invalid/package.zip"),
        ),
        ("/packages/0/record/path", json!("../package.zip")),
        ("/packages/0/signature", json!("00".repeat(64))),
        ("/packages/0/key", json!(public(&market.official))),
        ("/packages/0/app", json!(">=1000.0.0")),
        ("/packages/0/target", json!("windows-aarch64")),
        ("/packages/0/mode", json!("wasi")),
        ("/packages/0/reviewed", json!(false)),
        ("/source", json!("http://127.0.0.1:7777/index.json")),
        ("/format", json!(2)),
        ("/expires", json!(NOW)),
        ("/issued", json!(NOW + 1)),
    ] {
        market.doc = index.clone();
        *market.doc.pointer_mut(field).unwrap() = value;
        assert!(market.audit().is_err(), "{field}");
    }
    market.doc = index.clone();
    market.publish(compare());
    assert!(market.audit().is_err());
    market.doc = index.clone();
    let mut altered = compare();
    altered["name"] = json!("Another");
    market.publish(altered);
    assert!(market.audit().is_err());
    market.doc = index;
    market.doc["publishers"].as_array_mut().unwrap().push(json!({
        "publisher":"Other","keys":[{"public":public(&keypair()),"since":1}],"ids":["example.compare"]
    }));
    assert!(market.audit().is_err());
    for source in [
        "http://example.org/index.json",
        "http://127.0.0.1:100/a/index.json",
        "http://127.0.0.1:80/index.json?token=x",
        "http://name@127.0.0.1:90/index.json",
        "http://127.0.0.1:90/../index.json",
    ] {
        assert!(Policy::default()
            .isolated_market(source, &public(&market.root), "")
            .is_err());
    }
}

#[test]
fn signatures_do_not_grant_a_new_capability_or_permission_to_install_native_code() {
    for (raw, field, value) in [
        (echo(), "paid", json!(true)),
        (echo(), "forwarding", json!(true)),
        (
            echo(),
            "settings",
            json!([{"id":"provider","title":"Provider","kind":"dynamic"}]),
        ),
        (
            echo(),
            "permissions",
            json!({"network":["https://example.org"],"content":["readme"]}),
        ),
        (echo(), "publisher", json!("YeZi")),
        (echo(), "id", json!("dev.yezi.translate")),
        (echo(), "scripts", json!({"install":"bad"})),
        (echo(), "entry", json!("index.node")),
        (
            compare(),
            "requires",
            json!(["catalog.selection", "result.table", "asset.write"]),
        ),
        (compare(), "api", json!(3)),
        (compare(), "id", json!("yezi.echo")),
        (compare(), "entry", json!("setup.exe")),
        (
            compare(),
            "commands",
            json!([{"id":"write","location":"app.detail.actions","title":"write",
            "input":{"kind":"library.personal"},"result":"table"}]),
        ),
    ] {
        let mut market = Market::new();
        let mut raw = raw;
        raw[field] = value;
        market.publish(raw);
        assert!(market.audit().is_err(), "{field}");
    }
    for (js, extra) in [
        ("export default {}", Some("setup.exe")),
        ("import 'driver'; export default {}", None),
    ] {
        let mut market = Market::new();
        market.submit(compare(), &package(&compare().to_string(), js, extra));
        assert!(market.audit().is_err());
    }
    let mut market = Market::new();
    let mut raw = echo();
    raw["paid"] = json!(true);
    raw["forwarding"] = json!(true);
    market.submit(echo(), &zip(&raw.to_string()));
    assert!(market.audit().is_err());
}

#[test]
fn history_advances_through_key_rotation_but_never_replays_drops_or_reassigns_a_version() {
    let mut market = Market::new();
    market.publish(echo());
    let one = market.signed();
    assert!(market.check(&one, Some(&one)).is_err());
    market.doc["sequence"] = json!(2);
    let old_key = public(&market.author);
    let next = keypair();
    market.doc["publishers"][0]["keys"] =
        json!([{"public":old_key,"since":1},{"public":public(&next),"since":2}]);
    market.doc["packages"][0]["listed"] = json!(false);
    market.doc["revocations"] = json!([{"scope":"key","key":old_key}]);
    market.author = next;
    let mut v2 = echo();
    v2["version"] = json!("1.1.0");
    market.publish(v2);
    let two = market.signed();
    assert_eq!(market.check(&two, Some(&one)).unwrap().len(), 1);
    assert!(market.check(&one, Some(&two)).is_err());
    market.doc["sequence"] = json!(3);
    let good = market.doc.clone();
    for field in ["packages", "revocations", "publishers"] {
        market.doc = good.clone();
        market.doc[field].as_array_mut().unwrap().remove(0);
        assert!(
            market.check(&market.signed(), Some(&two)).is_err(),
            "{field}"
        );
    }
    market.doc = good;
    market.doc["publishers"][0]["keys"]
        .as_array_mut()
        .unwrap()
        .reverse();
    assert!(market.check(&market.signed(), Some(&two)).is_err());
}

#[test]
fn published_v2_cannot_be_replaced_with_a_later_v1_of_the_same_id() {
    let mut market = Market::new();
    market.publish(compare());
    let mut raw = echo();
    raw["id"] = json!("example.compare");
    raw["version"] = json!("2.0.0");
    market.publish(raw);
    assert!(matches!(market.audit(), Err(Error::UnsupportedApi)));
}

#[test]
fn each_revocation_scope_remains_binding_across_refreshes() {
    let mut market = Market::new();
    market.publish(compare());
    let hash = market.doc["packages"][0]["record"]["sha256"].clone();
    for revocation in [
        json!({"scope":"id","id":"example.compare"}),
        json!({"scope":"version","id":"example.compare","version":"1.0.0"}),
        json!({"scope":"digest","sha256":hash}),
        json!({"scope":"publisher","publisher":"Example"}),
        json!({"scope":"key","key":public(&market.author)}),
    ] {
        market.doc["revocations"] = json!([revocation]);
        assert!(
            matches!(market.audit(), Err(Error::Revoked)),
            "{revocation}"
        );
        market.doc["packages"][0]["listed"] = json!(false);
        let signed = market.signed();
        assert!(market.audit().unwrap().is_empty());
        market.doc["sequence"] = json!(2);
        market.doc["revocations"] = json!([]);
        assert!(matches!(
            market.check(&market.signed(), Some(&signed)),
            Err(Error::History)
        ));
        market.doc["sequence"] = json!(1);
        market.doc["packages"][0]["listed"] = json!(true);
    }
}

fn official_source(market: &mut Market) {
    std::mem::swap(&mut market.author, &mut market.official);
    market.doc["publishers"][0]["publisher"] = json!("YeZi");
    market.doc["publishers"][0]["keys"][0]["public"] = json!(public(&market.author));
    let raw: Value =
        serde_json::from_str(include_str!("../../../../assets/plugins/index.json")).unwrap();
    market.submit(
        raw["packages"][0]["manifest"].clone(),
        include_bytes!("../../../../assets/plugins/translate.zip"),
    );
    market.doc["packages"][0]["record"]["official"] = json!(true);
    std::mem::swap(&mut market.author, &mut market.official);
}

#[test]
fn only_a_separately_pinned_official_author_can_offer_the_bundled_contract() {
    let mut market = Market::new();
    official_source(&mut market);
    assert_eq!(market.audit().unwrap()[0].manifest.id, "dev.yezi.translate");
    let mut changed = market.doc["packages"][0]["record"]["manifest"].clone();
    changed["version"] = json!("1.1.0");
    std::mem::swap(&mut market.author, &mut market.official);
    market.publish(changed.clone());
    market.doc["packages"][1]["record"]["official"] = json!(true);
    std::mem::swap(&mut market.author, &mut market.official);
    assert_eq!(market.audit().unwrap().len(), 2);
    let pins = market.policy();
    market.official = keypair();
    assert!(matches!(market.audit(), Err(Error::Identity)));
    market.doc["packages"][1]["record"]["manifest"]["paid"] =
        json!(!changed["paid"].as_bool().unwrap());
    assert!(matches!(
        pins.review_market(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/plugins"),
            market.dir.path(),
            &market.signed(),
            None,
            NOW
        ),
        Err(Error::Unreviewed)
    ));
}

#[test]
fn only_canonical_signature_encoding_is_accepted() {
    let mut market = Market::new();
    market.publish(echo());
    let mut doc: Value = serde_json::from_slice(&market.signed()).unwrap();
    doc["signature"] = json!(doc["signature"].as_str().unwrap().to_uppercase());
    assert!(matches!(
        market.check(&encode(&doc), None),
        Err(Error::Signature)
    ));
    let author = &mut market.doc["packages"][0]["signature"];
    *author = json!(author.as_str().unwrap().to_uppercase());
    assert!(matches!(market.audit(), Err(Error::Signature)));
}
