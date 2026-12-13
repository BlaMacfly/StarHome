//! Ressources Windows de l'exécutable : icône StarHome et informations de version.
//! L'icône est produite par Build\New-LauncherAssets.ps1 depuis le logo fourni.

fn main() {
    println!("cargo:rerun-if-changed=assets/starhome.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/starhome.ico");
        res.set("ProductName", "StarHome");
        res.set("FileDescription", "StarHome — serveur WildStar local");
        res.set("CompanyName", "BlaMacfly");
        res.set("LegalCopyright", "© 2026 BlaMacfly. Tous droits réservés.");
        res.set("OriginalFilename", "StarHome.exe");
        res.set_language(0x040c); // français (France)
        res.compile().expect("ressources Windows (winresource : rc.exe du SDK Windows requis)");
    }
}
