//! Support ticket 16234: a calibration in 0.1.2-alpha.4 and earlier could save
//! a price ratio of hundreds of millions (× 350,680,000 for Krill). Such a
//! `profiles.json` still loads, the ratio reads as invalid (× 1 is in effect)
//! and the valid ratios of other providers are kept.

use std::path::Path;
use std::sync::Arc;

use superba_config::{ENV_SUPERBA_SECRET_BACKEND, JsonProfileStore};
use superba_core::{
    DataDir, LocalContext, MapEnv, Multiplier, PriceSettings, ProfileId, ProfileSet, ProfileStore,
};

fn context(root: &Path) -> LocalContext {
    LocalContext::new(
        root.join("home"),
        DataDir::new(root.join("data")),
        Arc::new(MapEnv::new().with(ENV_SUPERBA_SECRET_BACKEND, "file")),
    )
}

#[tokio::test]
async fn a_stored_absurd_ratio_loads_as_invalid() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = context(dir.path());
    let path = ctx.data_dir.profiles_json();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    // As the ticket's Superba wrote it.
    let mut value = serde_json::to_value(ProfileSet::default()).unwrap();
    value["settings"]["router"]["stats"]["prices"] = serde_json::json!({
        "ratio_by_profile": {"krill": 350680000.0, "relay": 0.3}
    });
    std::fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();

    let set = JsonProfileStore::new(ctx).load().await.unwrap();
    let prices = &set.settings.router.stats.prices;
    let krill = ProfileId::new("krill");
    let relay = ProfileId::new("relay");
    assert_eq!(prices.ratio(&krill), Multiplier::ONE);
    assert_eq!(prices.ratio(&relay), Multiplier::from_f64(0.3).unwrap());
    assert_eq!(
        prices.invalid_ratios(),
        [(krill, Multiplier::from_f64(350_680_000.0).unwrap())]
    );
    assert!(PriceSettings::is_valid_ratio(PriceSettings::MAX_RATIO));
    assert!(!PriceSettings::is_valid_ratio(Multiplier::from_ppm(
        PriceSettings::MAX_RATIO.ppm() + 1
    )));
    assert!(!PriceSettings::is_valid_ratio(Multiplier::from_ppm(0)));
}
