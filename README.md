# ytm-rust

YouTube Music için hafif bir Windows masaüstü uygulaması. Electron yerine Rust ve Windows'un kendi web motoru (WebView2) ile çalışır, tek bir 1,4 MB'lık dosyadır.

<img src="docs/sozler.png" alt="Senkron söz penceresi: çalan satır ortada, söylenen kelimeler parlak" width="360">

## Neden var?

YouTube'un resmi bir masaüstü uygulaması yok. Kullandığım Electron tabanlı uygulama kaydırırken takılıyor, harici monitörü çıkarınca da ekran dışında açılıyordu. Bu uygulama o iki sorunu çözmek için yazıldı.

## Özellikler

- **Doğru ekranda açılır.** Boyutunu ve yerini hatırlar. Kayıtlı monitör artık bağlı değilse görünen ekrana taşınır.
- **Senkron şarkı sözleri.** Ayrı pencerede satır satır ilerler. Satıra tıklayınca şarkı oraya sarar.
- **Söz penceresi ayarları.** Yazı boyutu, "Üstte tut" ve pencere konumu hatırlanır.
- **Windows ile uyumlu.** Medya denetimlerinde görünür, tam ekranı destekler, aynı anda tek kopya çalışır.
- **Sade.** YouTube Music ve Google giriş sayfaları dışındaki bağlantılar normal tarayıcıda açılır.

## Kurulum

### Hazır dosya

1. [Releases](../../releases/latest) sayfasından `ytm-rust.exe` dosyasını indir.
2. İstediğin klasöre koyup çalıştır.
3. Sağ üstten **Oturum aç** ile Google hesabına gir.

Dosya imzalı olmadığı için Windows SmartScreen ilk açılışta uyarabilir. Windows 10'da WebView2 yoksa [Microsoft'tan](https://developer.microsoft.com/microsoft-edge/webview2/) kurulur; Windows 11'de hazır gelir.

### Kaynaktan

[Rust](https://rustup.rs) ve Visual Studio C++ derleme araçları gerekir. Uygulama kapalıyken:

```powershell
powershell -ExecutionPolicy Bypass -File .\install.ps1
```

Betik uygulamayı derler, `%USERPROFILE%\.cargo\bin` içine kurar, masaüstü ve Başlat menüsüne **YTM Rust** kısayolunu ekler. Güncellemek için de aynı komut kullanılır.

## Kullanım

| İşlem | Nasıl |
|---|---|
| Söz penceresini aç veya kapat | Oynatıcı çubuğundaki söz düğmesi ya da `Ctrl+L` |
| Şarkıyı bir satıra sar | Söz satırına tıkla |
| Yazı boyutu | Söz penceresinde `A−` / `A+` |
| Ekran dışında kalan pencereyi geri getir | Uygulamayı yeniden aç |

## Performans

Eski uygulamayla (YouTube Music Desktop App 2.0.12, söz özelliği eklenmiş özel derleme) karşılaştırma. Ana sayfada aynı kaydırma, oturumsuz temiz profil, 144 Hz ekran, 15 Aralık 2026. Eski uygulama için 4, yeni uygulama için 5 geçerli turun ortalaması:

| Yaklaşık 7 saniyelik kaydırmada | Eski | ytm-rust |
|---|---|---|
| Uzun takılmaların toplamı | 2205 ms | 400 ms |
| 50 ms'den uzun süren kare | 14,5 | 5 |
| En uzun kare | 328 ms | 185 ms |

Bellek kullanımı benzer (700–800 MB), çünkü ikisi de Chromium tabanlı bir motor kullanır.

## Nasıl çalışır?

| Dosya | Görevi |
|---|---|
| `src/main.rs` | Pencereler, mesajlaşma, hangi adresin uygulama içinde açılacağı |
| `src/placement.rs` | Pencere konumunu kaydetme ve görünür ekrana sığdırma |
| `src/lyrics.rs` | Sözleri YouTube'dan alma, ayrıştırma, 7 günlük önbellek |
| `src/page.js` | YouTube Music sayfasına eklenen tek kod, yalnızca oynatıcı olaylarını dinler |
| `src/lyrics.html` | Söz penceresi |

Oturum, sözler ve pencere konumu yalnızca bilgisayarda, `%LOCALAPPDATA%\ytm-rust` klasöründe durur.

## Geliştirme

```powershell
cargo test
```

YouTube'a gerçek istek atan testi de çalıştırmak için `cargo test -- --ignored` kullanılır. Geliştirme kuralları [AGENTS.md](AGENTS.md) dosyasındadır.

## Bilinen sınırlar

- YouTube sözlerde yalnızca satır zamanını verir. Kelime vurgusu, kelime uzunluğuna göre tahmindir.
- Sözler YouTube'un belgelenmemiş adreslerinden alınır. YouTube bunları değiştirirse söz özelliği güncelleme ister.
- Tepsi simgesi, Discord ve Last.fm desteği yok.

## Lisans

[GPL-3.0](LICENSE). Söz bulma ve ayrıştırma kodu [ytmdesktop](https://github.com/ytmdesktop/ytmdesktop) için geliştirilen söz özelliğinden uyarlandı; ilk hâli ShorMeneses ve Nactrimo'nun katkısıdır.

YouTube ve YouTube Music, Google LLC'nin markalarıdır. Bu proje Google ile bağlantılı değildir.
