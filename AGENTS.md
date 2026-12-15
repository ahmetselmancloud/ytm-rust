# ytm-rust — Proje Kuralları

**Amaç:** Selman'ın günlük kullandığı, kasmayan YouTube Music Windows uygulaması. Electron tabanlı YouTube Music Desktop App'in yerine yazıldı.
**Yığın:** Rust, `tao` (pencere), `wry` (WebView2), `ureq` (söz istekleri). Dosya yapısı ve özellikler: `README.md`.

## Komutlar
- Test: `cargo test` (YouTube'a gerçek istek: `cargo test -- --ignored`)
- Kurulum / güncelleme: uygulama kapalıyken `install.ps1`
- Canlı inceleme: `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9334` ile başlat. Gerçek oturuma dokunmamak için `LOCALAPPDATA` değişkenini deneme klasörüne çevir.

## Kurallar
- `src/page.js` yalnızca oynatıcı olaylarını dinler. Sayfaya `MutationObserver` veya sürekli tarama eklenmez (kasma nedeni).
- İki web görünümü aynı `BROWSER_ARGS` değerini kullanmalı, farklı olursa ikincisi açılmaz.
- `ureq` + `native-tls` için `RootCerts::PlatformVerifier` şart, yoksa her HTTPS isteği sertifika hatası verir.
- Claude masaüstü uygulamasından başlatılan süreçler AppData'nın özel kopyasını görebilir. Kurulum ve gerçek oturum Selman'ın terminalinden başlatılır.

## Alt model veri güvenliği
- **Seviye 1 (hiçbir alt modele verilmez):** `%LOCALAPPDATA%\ytm-rust` (Google oturum çerezleri), `.env*`, `CLAUDE.local.md`
- **Seviye 2:** `src/`, `README.md`, bu dosya
- **Seviye 3:** yalnızca anonim, yol ve proje adı içermeyen parçalar

## Yayın
- Depo: `ahmetselmancloud/ytm-rust` (özel). Sürüm: `Cargo.toml` sürümünü artır, `v<sürüm>` etiketiyle `ytm-rust.exe` ekleyerek GitHub release aç.

## Durum (2026-12-15)
- Kuruldu, Google girişi çalışıyor. Temiz profilde kaydırma ölçümü: uzun takılmalar toplamı 2,2 sn -> 0,4 sn, en kötü donma 328 ms -> 185 ms (ortalamalar).
- **Sonraki adım:** Selman'ın birkaç günlük kullanımından geri bildirim.
- Eski uygulama kurulu kalacak: `youtubemusic-downloader` ona bağlı.
