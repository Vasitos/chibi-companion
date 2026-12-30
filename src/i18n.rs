//! Every text of Chibi Studio and the companion in Spanish, English and Japanese.
//!
//! Works like gettext: the code holds the Spanish text, `tr("Galería")`, and [`TEXTS`]
//! its translations. The tests fail when a text used in the code has no row here, or
//! when a row is no longer used.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

/// The user's choice, saved in `settings.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    #[default]
    Auto,
    Es,
    En,
    Ja,
}

/// A language the app is translated to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Es,
    En,
    Ja,
}

impl Language {
    pub const ALL: [Self; 4] = [Self::Auto, Self::Es, Self::En, Self::Ja];

    /// Each language in its own words, so anyone can find theirs.
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Auto => "Auto (OS)",
            Self::Es => "Español",
            Self::En => "English",
            Self::Ja => "日本語",
        }
    }

    pub fn resolve(self) -> Lang {
        match self {
            Self::Auto => detect_os_language(),
            Self::Es => Lang::Es,
            Self::En => Lang::En,
            Self::Ja => Lang::Ja,
        }
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(Lang::Es as u8);

/// Changes the language of every text from now on. Without a Japanese font installed
/// Japanese would be unreadable, so English is used instead.
pub fn set_language(choice: Language) {
    let lang = match choice.resolve() {
        Lang::Ja if crate::renderer::cjk_font().is_none() => Lang::En,
        lang => lang,
    };
    CURRENT.store(lang as u8, Ordering::Relaxed);
}

pub fn current() -> Lang {
    match CURRENT.load(Ordering::Relaxed) {
        0 => Lang::Es,
        1 => Lang::En,
        _ => Lang::Ja,
    }
}

/// Translates a Spanish text; one without a translation is returned as it is.
pub fn tr(es: &str) -> &str {
    tr_in(current(), es)
}

/// Like [`tr`], replacing `{0}`, `{1}`… with `args`.
pub fn trf(es: &str, args: &[&dyn Display]) -> String {
    fill(tr(es), args)
}

fn tr_in(lang: Lang, es: &str) -> &str {
    static INDEX: OnceLock<HashMap<&str, (&str, &str)>> = OnceLock::new();
    if lang == Lang::Es {
        return es;
    }
    let index = INDEX.get_or_init(|| TEXTS.iter().map(|&(es, en, ja)| (es, (en, ja))).collect());
    match index.get(es) {
        Some((en, _)) if lang == Lang::En => en,
        Some((_, ja)) => ja,
        None => es,
    }
}

fn fill(template: &str, args: &[&dyn Display]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        let (before, tail) = rest.split_at(start);
        out.push_str(before);
        let slot = tail[1..].split_once('}');
        let arg = slot.and_then(|(n, _)| args.get(n.parse::<usize>().ok()?));
        match (slot, arg) {
            (Some((_, after)), Some(arg)) => {
                out.push_str(&arg.to_string());
                rest = after;
            }
            _ => {
                out.push('{');
                rest = &tail[1..];
            }
        }
    }
    out + rest
}

#[cfg(target_os = "windows")]
fn detect_os_language() -> Lang {
    // Declared here because the `windows` crate hides it behind a feature we do not use.
    #[link(name = "kernel32")]
    extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    match unsafe { GetUserDefaultUILanguage() } {
        0 => from_locale(&std::env::var("LANG").unwrap_or_default()),
        id => from_windows_id(id),
    }
}

#[cfg(not(target_os = "windows"))]
fn detect_os_language() -> Lang {
    let locale = pick_locale(|name| std::env::var(name).ok());
    // Apps opened from the Finder get no locale variables.
    #[cfg(target_os = "macos")]
    let locale = locale.or_else(|| {
        let out = std::process::Command::new("defaults")
            .args(["read", "-g", "AppleLocale"])
            .output()
            .ok()?;
        String::from_utf8(out.stdout).ok()
    });
    from_locale(&locale.unwrap_or_default())
}

#[cfg_attr(target_os = "windows", allow(dead_code))]
fn pick_locale(var: impl Fn(&str) -> Option<String>) -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|name| var(name).filter(|value| !value.is_empty()))
}

fn from_locale(locale: &str) -> Lang {
    match locale
        .split(['_', '-', '.', '@'])
        .next()
        .unwrap_or("")
        .trim()
    {
        "es" => Lang::Es,
        "ja" => Lang::Ja,
        _ => Lang::En,
    }
}

/// The primary language is in the low 10 bits; the rest is the region.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn from_windows_id(id: u16) -> Lang {
    match id & 0x3ff {
        0x0a => Lang::Es,
        0x11 => Lang::Ja,
        _ => Lang::En,
    }
}

/// `(Spanish, English, Japanese)`.
#[rustfmt::skip]
static TEXTS: &[(&str, &str, &str)] = &[
    // ---- Chibi Studio: window, sidebar and tray ----
    ("Galería", "Gallery", "ギャラリー"),
    ("Editor", "Editor", "エディター"),
    ("Crear personaje", "Create character", "キャラクター作成"),
    ("Ajustes", "Settings", "設定"),
    ("Abrir Chibi Studio", "Open Chibi Studio", "Chibi Studio を開く"),
    ("Lanzar / Mostrar Chibi", "Launch / Show Chibi", "ちびキャラを起動 / 表示"),
    ("Rendimiento: Eco", "Performance: Eco", "パフォーマンス：エコ"),
    ("Rendimiento: Balanceado", "Performance: Balanced", "パフォーマンス：バランス"),
    ("Rendimiento: Fluido", "Performance: Smooth", "パフォーマンス：なめらか"),
    ("Salir completamente", "Quit completely", "完全に終了"),
    ("Llamando a tu chibi…", "Calling your chibi…", "ちびキャラを呼んでいます…"),
    ("¡Aquí está tu chibi!", "Here is your chibi!", "ちびキャラが来ました！"),
    ("Tu chibi ya está en pantalla", "Your chibi is already on screen", "ちびキャラはすでに画面にいます"),
    ("{0} ya está en pantalla", "{0} is now on screen", "{0} が画面に登場しました"),
    ("Importando personaje…", "Importing character…", "キャラクターをインポート中…"),
    ("Exportando personaje…", "Exporting character…", "キャラクターをエクスポート中…"),
    ("Esperando el diálogo de archivos…", "Waiting for the file dialog…", "ファイルの選択を待っています…"),
    ("Exportar personaje", "Export character", "キャラクターをエクスポート"),
    ("Elegir imagen", "Choose image", "画像を選ぶ"),
    ("Imágenes", "Images", "画像"),
    ("{0} importado como «{1}»", "{0} imported as “{1}”", "{0} を「{1}」としてインポートしました"),
    ("Guardado en {0}", "Saved to {0}", "{0} に保存しました"),
    ("Imagen guardada en {0}", "Image saved to {0}", "画像を {0} に保存しました"),
    ("Guarda o descarta los cambios antes de cerrar", "Save or discard your changes before closing", "閉じる前に変更を保存または破棄してください"),
    ("Todavía no se puede cerrar: {0}", "Can't close yet: {0}", "まだ閉じられません：{0}"),

    // ---- Updates and What's New ----
    ("Nueva versión {0} disponible", "New version {0} available", "新しいバージョン {0} があります"),
    ("Actualizar ahora", "Update now", "今すぐ更新"),
    ("Descargar", "Download", "ダウンロード"),
    ("Ignorar esta versión", "Skip this version", "このバージョンをスキップ"),
    ("Notas de la versión", "Release notes", "リリースノート"),
    ("Descargando {0}… {1} %", "Downloading {0}… {1}%", "{0} をダウンロード中… {1}%"),
    ("Verificando la descarga…", "Verifying the download…", "ダウンロードを検証中…"),
    ("Instalando…", "Installing…", "インストール中…"),
    ("Reiniciando…", "Restarting…", "再起動中…"),
    ("{0} está lista", "{0} is ready", "{0} の準備ができました"),
    ("Se reiniciará cuando guardes o descartes los cambios del editor", "It will restart once you save or discard your changes in the editor", "エディターの変更を保存または破棄すると再起動します"),
    ("No se pudo actualizar", "Couldn't update", "更新できませんでした"),
    ("Consulta las novedades en la página de descarga", "See what's new on the download page", "新機能はダウンロードページをご覧ください"),
    ("Ver todos los cambios en GitHub", "See every change on GitHub", "GitHub ですべての変更を見る"),
    ("¡Entendido!", "Got it!", "OK！"),
    ("Ver novedades", "What's New", "新機能"),
    ("Actualizaciones", "Updates", "アップデート"),
    ("Buscar actualizaciones automáticamente", "Check for updates automatically", "アップデートを自動で確認する"),
    ("Instalar actualizaciones automáticamente", "Install updates automatically", "アップデートを自動でインストールする"),
    ("Se descargan y verifican en segundo plano. La nueva versión se usa la próxima vez que abras la app.", "They are downloaded and verified in the background. The new version is used the next time you open the app.", "バックグラウンドでダウンロードと検証を行い、次回アプリを開いたときに新しいバージョンになります。"),
    ("Actualizar personajes automáticamente", "Update characters automatically", "キャラクターを自動で更新する"),
    ("Se revisan junto con la app. No se tocan los personajes que editaste ni los que regresaste a una versión anterior.", "They are checked together with the app. Characters you edited or took back to an older version are left alone.", "アプリと同時に確認します。編集したキャラクターや以前のバージョンに戻したキャラクターは変更しません。"),
    ("{0} personajes actualizados", "{0} characters updated", "{0} 体のキャラクターを更新しました"),
    ("«{0}» volvió a la v{1} y se quedará ahí hasta que pulses Actualizar", "“{0}” is back to v{1} and will stay there until you press Update", "「{0}」を v{1} に戻しました。「更新」を押すまでこのままです"),
    ("Otra versión", "Other version", "別のバージョン"),
    ("Perderás tus cambios", "You will lose your edits", "編集内容は失われます"),
    ("Tiene cambios tuyos", "Has your edits", "編集済み"),
    ("Se usará la próxima vez que abras la app", "It will be used the next time you open the app", "次回アプリを開いたときに使われます"),
    ("Reiniciar ahora", "Restart now", "今すぐ再起動"),
    ("Buscar actualizaciones ahora", "Check for updates now", "今すぐ確認"),
    ("Versión instalada v{0}", "Installed version v{0}", "インストール済み v{0}"),
    ("Buscando…", "Checking…", "確認中…"),
    ("Al día v{0}", "Up to date v{0}", "最新です v{0}"),
    ("Disponible {0}", "{0} available", "{0} が利用できます"),
    ("No se pudo comprobar. Inténtalo más tarde.", "Couldn't check. Try again later.", "確認できませんでした。後でもう一度お試しください。"),
    ("Cada hora", "Every hour", "1時間ごと"),
    ("Cada día", "Every day", "毎日"),
    ("Cada semana", "Every week", "毎週"),
    ("Cada {0} horas", "Every {0} hours", "{0}時間ごと"),

    // ---- Settings ----
    ("Guardar configuración", "Save settings", "設定を保存"),
    ("Configuración guardada", "Settings saved", "設定を保存しました"),
    ("Descartar", "Discard", "破棄"),
    ("Idioma", "Language", "言語"),
    ("Se aplica al instante en Chibi Studio y en los menús del chibi.", "Applies right away to Chibi Studio and the chibi's menus.", "Chibi Studio とちびキャラのメニューにすぐ反映されます。"),
    ("Falta una fuente japonesa: instala Noto Sans CJK y reinicia la app. Mientras tanto se usa inglés.", "No Japanese font found: install Noto Sans CJK and restart the app. English is used until then.", "日本語フォントが見つかりません。Noto Sans CJK をインストールしてアプリを再起動してください。それまでは英語で表示します。"),
    ("Apariencia", "Appearance", "外観"),
    ("Modo oscuro", "Dark mode", "ダークモード"),
    ("Modo claro", "Light mode", "ライトモード"),
    ("Oscuro (Midnight)", "Dark (Midnight)", "ダーク (ミッドナイト)"),
    ("Claro (Porcelana)", "Light (Porcelain)", "ライト (ポーセリン)"),
    ("Sakura (Rosa pastel)", "Sakura (Pastel pink)", "さくら (パステルピンク)"),
    ("Lavanda (Cyber Violet)", "Lavender (Cyber Violet)", "ラベンダー (サイバー紫)"),
    ("Menta (Matcha)", "Mint (Matcha)", "ミント (抹茶)"),
    ("Océano (Azul profundo)", "Ocean (Deep blue)", "オーシャン (ディープブルー)"),
    ("Ritmo de acciones", "Action pace", "行動のペース"),
    ("Cuánto espera tu chibi entre una acción espontánea y la siguiente.", "How long your chibi waits between one spontaneous action and the next.", "ちびキャラが自分から次の行動をするまでの間隔です。"),
    ("Muy rápido (~3 seg)", "Very fast (~3 s)", "とても速い (約3秒)"),
    ("Rápido (~6 seg)", "Fast (~6 s)", "速い (約6秒)"),
    ("Normal (~10 seg)", "Normal (~10 s)", "ふつう (約10秒)"),
    ("Tranquilo (~30 seg)", "Calm (~30 s)", "ゆったり (約30秒)"),
    ("Cada 1 minuto", "Every minute", "1分ごと"),
    ("Cada 2 minutos", "Every 2 minutes", "2分ごと"),
    ("Cada 3 minutos", "Every 3 minutes", "3分ごと"),
    ("Cada 5 minutos", "Every 5 minutes", "5分ごと"),
    ("Sonido de alarmas", "Alarm sound", "アラーム音"),
    ("Campanita dulce", "Sweet chime", "やさしいチャイム"),
    ("Cristal kawaii", "Kawaii crystal", "かわいいクリスタル"),
    ("Campana zen (suave)", "Zen bell (soft)", "禅の鐘 (やわらかめ)"),
    ("Melodía chibi 8-bit", "Chibi 8-bit melody", "ちび8ビットメロディ"),
    ("Sonido personalizado", "Custom sound", "カスタム音声"),
    ("Silencio (solo visual)", "Silent (visual only)", "無音 (表示のみ)"),
    ("Archivo: {0}", "File: {0}", "ファイル：{0}"),
    ("No se encuentra «{0}»; mientras tanto sonará Campanita dulce", "Can't find “{0}”; Sweet chime will play instead", "「{0}」が見つかりません。代わりに「やさしいチャイム」が鳴ります"),
    ("Volumen", "Volume", "音量"),
    ("Voz del personaje", "Character voice", "キャラクターの声"),
    (
        "Algunos personajes hacen sus propios sonidos al hablar. Usa el volumen de las alarmas.",
        "Some characters make their own sounds when they speak. Uses the alarm volume.",
        "話すときに独自の音を出すキャラクターがいます。音量はアラームと同じです。",
    ),
    ("Probar sonido", "Test sound", "試聴する"),
    ("Elegir archivo…", "Choose file…", "ファイルを選ぶ…"),
    ("Suena al terminar el Pomodoro o el temporizador y con los avisos del calendario.", "Plays when a Pomodoro or timer ends and for calendar reminders.", "ポモドーロやタイマーの終了時と、カレンダーの通知時に鳴ります。"),
    ("Elegir sonido de alarma", "Choose an alarm sound", "アラーム音を選ぶ"),
    ("El nombre de ese archivo tiene caracteres no válidos", "That file name has invalid characters", "ファイル名に使えない文字が含まれています"),
    ("Modo guardado: {0}", "Saved mode: {0}", "保存済みのモード：{0}"),
    ("Modos de rendimiento", "Performance modes", "パフォーマンスモード"),
    ("Consumo de recursos", "Resource usage", "リソース使用量"),
    ("Cada 2 segundos", "Every 2 seconds", "2秒ごと"),
    ("En pausa", "Paused", "一時停止中"),
    ("Mascota", "Companion", "ちびキャラ"),
    ("Total de la app", "App total", "アプリ全体"),
    ("Sin iniciar", "Not running", "未起動"),
    ("Midiendo…", "Measuring…", "計測中…"),
    ("No disponible", "Unavailable", "取得できません"),
    ("CPU sobre la capacidad disponible. La suma de RAM residente puede contar memoria compartida dos veces.", "CPU is a share of available capacity. Adding resident RAM can count shared memory twice.", "CPUは利用可能な処理能力に対する割合です。常駐メモリの合計には共有メモリが重複して含まれる場合があります。"),
    ("Estimación del modo seleccionado", "Selected mode estimate", "選択したモードの推定値"),
    ("Guarda para aplicar el modo a tu chibi.", "Save to apply the mode to your chibi.", "保存するとちびキャラに適用されます。"),
    ("Ver consumo y modos de rendimiento", "View resource usage and performance modes", "リソース使用量とパフォーマンスモードを表示"),
    ("RAM residente", "Resident RAM", "常駐メモリ"),
    ("CPU", "CPU", "CPU"),
    ("Liberar memoria al minimizar", "Free memory when minimized", "最小化時にメモリを解放"),
    ("Al minimizar, Studio se cierra y libera su RAM. Tu chibi sigue activo. Puedes volver a la misma sección desde la bandeja o el menú del chibi. Si hay cambios pendientes, Studio te preguntará si quieres guardarlos.", "Minimizing closes Studio and frees its RAM. Your chibi stays active. Reopen the same section from the tray or your chibi’s menu. Studio will ask you to save any pending changes.", "最小化するとStudioを終了してメモリを解放します。ちびキャラは動き続けます。トレイやちびキャラのメニューから元の画面に戻れます。未保存の変更があれば、保存するか確認します。"),
    ("Con esta opción activa, volver a abrir Studio puede tardar un poco más de lo normal.", "With this option enabled, reopening Studio may take a little longer than usual.", "この設定を有効にすると、Studioを再び開くのに通常より少し時間がかかる場合があります。"),
    ("¿Quieres guardar los cambios antes de minimizar Studio?", "Save your changes before minimizing Studio?", "Studioを最小化する前に変更を保存しますか？"),
    ("¿Quieres guardar los cambios antes de cerrar Studio?", "Save your changes before closing Studio?", "Studioを閉じる前に変更を保存しますか？"),
    ("¿Quieres guardar los cambios antes de salir de la aplicación?", "Save your changes before quitting the app?", "アプリを終了する前に変更を保存しますか？"),
    ("Si tu escritorio no detecta la minimización, usa «Minimizar Studio» en el menú lateral.", "If your desktop doesn’t report minimization, use “Minimize Studio” in the sidebar.", "最小化が検出されない環境では、サイドバーの「Studioを最小化」を使ってください。"),
    ("Minimizar Studio", "Minimize Studio", "Studioを最小化"),
    ("Información", "About", "アプリ情報"),
    ("Autores", "Authors", "作者"),
    ("Creador", "Creator", "制作者"),
    ("Licencia", "License", "ライセンス"),
    ("Sitio web", "Website", "公式サイト"),
    ("Código fuente", "Source code", "ソースコード"),
    ("Sistema", "System", "システム"),
    ("Rendimiento", "Performance", "パフォーマンス"),
    ("Optimizado", "Optimized", "最適化"),
    ("Ahorra RAM con sprites de hasta 224 px. Mantiene 60 FPS, animaciones y partículas.", "Keeps 60 FPS in motion, animations and particles. Saves RAM with sprites up to 224 px.", "移動時の60 FPS、アニメーション、パーティクルを維持し、最大224pxのスプライトでメモリを節約します。"),
    ("Ultra Eco", "Ultra Eco", "超エコ"),
    ("Máximo ahorro de RAM con sprites de 192 px y 3 poses extra. Usa los mismos efectos que Eco.", "Saves the most RAM with sprites up to 192 px and 3 extra poses. Uses the same effects as Eco.", "最大192px、追加ポーズ3個でメモリを最も節約します。エフェクトはエコと同じです。"),
    ("Eco", "Eco", "エコ"),
    ("Reduce el consumo a 30 FPS y 256 px. Desactiva partículas y animaciones de varios cuadros.", "Saves power with 30 FPS in motion and sprites up to 256 px. Disables particles and multi-frame animations.", "移動時は30 FPS、スプライトは最大256pxで省電力に。パーティクルと複数フレームのアニメーションをオフにします。"),
    ("Balanceado", "Balanced", "バランス"),
    ("Para el uso diario. Hasta 512 px, 60 FPS en movimiento y 20 en reposo.", "For everyday use. Combines 60 FPS in motion and 20 at rest with sprites up to 512 px for larger chibis.", "普段使いに。移動時は60 FPS、待機時は20 FPS。大きなちびキャラにも最大512pxで対応します。"),
    ("Fluido", "Smooth", "なめらか"),
    ("Sube a 30 FPS en reposo y guarda 12 poses extra. Puede usar más CPU y RAM.", "Raises idle playback to 30 FPS and caches 12 extra poses. Smoother motion can use more CPU and RAM.", "待機時は30 FPSで、追加のポーズを12個保持します。動きが滑らかになる分、CPUとメモリの使用量が増える場合があります。"),
    ("Personalizado", "Custom", "カスタム"),
    ("Parte del modo elegido. Ajusta abajo los FPS, la resolución, la caché y los efectos por separado.", "Starts from the selected mode. Adjust FPS, resolution, cache and effects individually below.", "選択したモードをもとに、下でFPS、解像度、キャッシュ、エフェクトを個別に調整できます。"),
    ("FPS en movimiento", "FPS while moving", "動作中の FPS"),
    ("FPS en reposo", "FPS while idle", "待機中の FPS"),
    ("FPS durmiendo", "FPS while sleeping", "睡眠中の FPS"),
    ("Resolución máxima de sprites", "Maximum sprite resolution", "スプライトの最大解像度"),
    ("Sprites en memoria", "Sprites kept in memory", "メモリ内のスプライト数"),
    ("Revisar actividad cada", "Check activity every", "アクティビティの確認間隔"),
    ("Partículas (corazones, notas, destellos)", "Particles (hearts, notes, sparkles)", "パーティクル (ハート・音符・きらめき)"),
    ("Animaciones de varios cuadros", "Multi-frame animations", "複数フレームのアニメーション"),
    ("RAM máxima de sprites", "Maximum sprite RAM", "スプライトの最大 RAM"),
    ("Redibujos por segundo (media)", "Redraws per second (average)", "1秒あたりの再描画 (平均)"),
    ("Estimación: 70 % del tiempo en reposo, 20 % en movimiento y 10 % durmiendo.", "Estimate: idle 70% of the time, moving 20% and sleeping 10%.", "見積もり：待機70%、動作20%、睡眠10%の場合。"),
    ("Igual que Balanceado", "Same as Balanced", "「バランス」と同じ"),
    ("{0} % menos que Balanceado", "{0}% less than Balanced", "「バランス」より{0}%少ない"),
    ("{0} % más que Balanceado", "{0}% more than Balanced", "「バランス」より{0}%多い"),

    // ---- Chibi Link page ----
    ("El chibi de tu amigo aparece en tu pantalla, y el tuyo en la suya", "Your friend's chibi appears on your screen, and yours on theirs", "友だちのちびキャラがあなたの画面に、あなたのちびキャラが友だちの画面に現れます"),
    ("Guardar cambios", "Save changes", "変更を保存"),
    ("Cambios guardados", "Changes saved", "変更を保存しました"),
    ("Activar Chibi Link", "Turn on Chibi Link", "Chibi Link をオンにする"),
    ("Tu apodo", "Your nickname", "ニックネーム"),
    ("Código de emparejamiento (el mismo en los dos equipos)", "Pairing code (the same on both computers)", "ペアリングコード (両方のPCで同じもの)"),
    ("Generar código", "Generate code", "コードを生成"),
    ("Copiar", "Copy", "コピー"),
    ("Código copiado", "Code copied", "コードをコピーしました"),
    ("Compártelo solo con tu amigo: cifra de extremo a extremo todo lo que se envían.", "Share it only with your friend: it encrypts everything you send each other end to end.", "友だちだけに共有してください。このコードで、やり取りはすべてエンドツーエンドで暗号化されます。"),
    ("Opciones avanzadas", "Advanced options", "詳細オプション"),
    ("Servidor de retransmisión", "Relay server", "中継サーバー"),
    ("Debe ser el mismo en los dos equipos. Vacío usa {0}", "It must be the same on both computers. Leave empty to use {0}", "両方のPCで同じものにしてください。空欄の場合は {0} を使います"),
    ("Todavía no se ha conectado nadie con este código.", "Nobody has connected with this code yet.", "このコードではまだ誰も接続していません。"),
    ("Personaje: {0}", "Character: {0}", "キャラクター：{0}"),
    ("Se reconecta solo cuando los dos están en línea.", "It reconnects by itself when you are both online.", "ふたりともオンラインになると自動で再接続します。"),
    ("Olvidar conexión", "Forget connection", "接続情報を削除"),
    ("Borra el código y el amigo recordado de este equipo", "Deletes the code and the remembered friend from this computer", "このPCからコードと友だちの記録を削除します"),
    ("Conexión olvidada", "Connection forgotten", "接続情報を削除しました"),
    ("Chibi Link en pausa; el código sigue guardado", "Chibi Link paused; your code is still saved", "Chibi Link を一時停止しました。コードは保存されています"),
    ("Chibi Link activado", "Chibi Link is on", "Chibi Link をオンにしました"),

    // ---- Gallery ----
    ("Elige quién te acompaña y comparte tus personajes", "Choose who keeps you company and share your characters", "一緒に過ごすキャラクターを選んだり、共有したりできます"),
    ("Lanzar chibi", "Launch chibi", "ちびキャラを起動"),
    ("Importar .chibipack", "Import .chibipack", ".chibipack をインポート"),
    ("Importar personaje", "Import character", "キャラクターをインポート"),
    ("Todavía no hay personajes.", "There are no characters yet.", "キャラクターはまだいません。"),
    ("Importa un .chibipack o crea uno desde tus dibujos.", "Import a .chibipack or create one from your drawings.", ".chibipack をインポートするか、自分の絵から作成しましょう。"),
    ("por {0} · {1} sprites", "by {0} · {1} sprites", "作者：{0} · スプライト{1}枚"),
    ("Activo", "Active", "使用中"),
    ("Animado", "Animated", "アニメ付き"),
    ("Caída alta", "High fall", "高所からの落下"),
    ("Mostrar", "Show", "表示"),
    ("Activar", "Use", "使う"),
    ("Editar", "Edit", "編集"),
    ("Exportar", "Export", "エクスポート"),
    ("Guardar como .chibipack para compartir", "Save as a .chibipack to share", "共有用に .chibipack として保存"),

    // ---- Poses ----
    ("Reposo (idle)", "Idle", "待機 (idle)"),
    ("Parpadeo", "Blink", "まばたき"),
    ("Sentado", "Sitting", "座る"),
    ("Saludo", "Wave", "手を振る"),
    ("Caminar", "Walk", "歩く"),
    ("Correr", "Run", "走る"),
    ("Feliz", "Happy", "うれしい"),
    ("Salto", "Jump", "ジャンプ"),
    ("Guiño", "Wink", "ウインク"),
    ("Tímido", "Shy", "照れる"),
    ("Puchero", "Pout", "ふくれっ面"),
    ("Enfadado", "Angry", "怒る"),
    ("Sorpresa", "Surprised", "びっくり"),
    ("Llanto", "Cry", "泣く"),
    ("Dormir", "Sleep", "眠る"),
    ("Relax", "Relax", "リラックス"),
    ("Beber", "Drink", "飲む"),
    ("Merienda", "Snack", "おやつ"),
    ("Arrastrado", "Dragged", "つままれる"),
    ("Caída", "Fall", "落下"),
    ("Trepar", "Climb", "登る"),
    ("Música", "Music", "音楽"),
    ("Música intensa", "Music hype", "音楽ノリノリ"),
    ("Palomitas", "Popcorn", "ポップコーン"),
    ("Estudio", "Study", "勉強"),
    ("Curioso", "Curious", "興味津々"),
    ("Espiar", "Peek", "のぞき見"),
    ("Gamer", "Gaming", "ゲーム"),
    ("Baile", "Dance", "ダンス"),
    ("Falta el sprite «idle»", "The “idle” sprite is missing", "「idle」スプライトがありません"),
    ("Pausar", "Pause", "一時停止"),
    ("Reproducir", "Play", "再生"),

    // ---- Editor ----
    ("Presentación", "Introduction", "登場"),
    ("Despedida", "Goodbye", "お別れ"),
    ("Caricias", "Petting", "なでなで"),
    ("Al arrastrar", "When dragged", "つままれた時"),
    ("Al despertar", "When waking up", "目覚めた時"),
    ("Pillado espiando", "Caught peeking", "のぞき見がバレた時"),
    ("Enfado", "Anger", "怒り"),
    ("Pelota: esperando", "Ball: waiting", "ボール：待つとき"),
    ("Pelota: al lanzar", "Ball: throwing", "ボール：投げるとき"),
    ("Pelota: al atrapar", "Ball: catching", "ボール：取ったとき"),
    ("Pelota: al terminar", "Ball: game over", "ボール：終わり"),
    ("¡Aquí, aquí!", "Over here!", "こっちこっち！"),
    ("¡Lánzala, no la dejo caer!", "Throw it, I won't drop it!", "投げて！落とさないよ！"),
    ("¡Ahí va!", "Here it comes!", "いくよー！"),
    ("¡Atrápala!", "Catch!", "取って！"),
    ("¡Esta va con efecto!", "This one has a spin!", "カーブをかけるよ！"),
    ("¡La tengo!", "Got it!", "取った！"),
    ("¡Buen pase!", "Nice throw!", "ナイスパス！"),
    ("¡Uy, casi se me va!", "Whoa, almost dropped it!", "わっ、落とすところだった！"),
    ("¡Qué buen equipo hacemos!", "We make a great team!", "最高のチームだね！"),
    ("¡Otra ronda, porfa!", "One more round, please!", "もう一回やろう！"),
    ("Juego: al invitar", "Game: inviting", "ゲーム：誘うとき"),
    ("Juego: al aceptar", "Game: accepting", "ゲーム：受けるとき"),
    ("Juego: al ganar", "Game: winning", "ゲーム：勝ったとき"),
    ("Juego: al perder", "Game: losing", "ゲーム：負けたとき"),
    ("Atrapadas: al perseguir", "Tag: chasing", "鬼ごっこ：追うとき"),
    ("Atrapadas: al huir", "Tag: running away", "鬼ごっこ：逃げるとき"),
    ("Duelo de baile", "Dance-off", "ダンスバトル"),
    ("Partida juntos", "Gaming together", "いっしょにゲーム"),
    ("Viendo algo juntos", "Watching together", "いっしょに鑑賞"),
    ("¿Piedra, papel o tijera?", "Rock, paper, scissors?", "じゃんけんしよう！"),
    ("¡Te reto a un juego!", "I challenge you!", "勝負しよう！"),
    ("¡Va, te voy a ganar!", "You're on!", "よーし、負けないよ！"),
    ("¡Acepto el reto!", "Challenge accepted!", "受けて立つ！"),
    ("¡Gané! ¡Yupi!", "I won! Yay!", "勝ったー！"),
    ("¡Qué buena partida!", "What a good game!", "いい勝負だったね！"),
    ("Jo… ¡la revancha!", "Aww… rematch!", "うう…もう一回！"),
    ("¡Me dejé ganar!", "I let you win!", "わざと負けたんだよ！"),
    ("¡Te voy a atrapar!", "I'm gonna get you!", "つかまえちゃうぞ！"),
    ("¡Tú corres, yo te sigo!", "You run, I'll chase!", "待てー！"),
    ("¡A que no me alcanzas!", "Can't catch me!", "ここまでおいで！"),
    ("¡Más rápido, tortuga!", "Too slow!", "遅い遅い！"),
    ("¡Mira este paso!", "Watch this move!", "このステップを見て！"),
    ("¡Supera esto!", "Top this!", "これに勝てる？"),
    ("¡Esta ronda es mía!", "This round is mine!", "このラウンドはもらった！"),
    ("¡Cúbreme, cúbreme!", "Cover me, cover me!", "援護して！"),
    ("¿Me das palomitas?", "Can I have some popcorn?", "ポップコーンちょうだい！"),
    ("¡Shhh, viene lo bueno!", "Shh, here comes the good part!", "しーっ、いいところ！"),
    ("¡Piedra, papel…!", "Rock, paper…!", "じゃん、けん…！"),
    ("¡Piedra!", "Rock!", "グー！"),
    ("¡Papel!", "Paper!", "パー！"),
    ("¡Tijera!", "Scissors!", "チョキ！"),
    ("Los chibis juegan entre ellos de vez en cuando", "Chibis play together from time to time", "ちび同士がときどき一緒に遊ぶ"),
    ("Piedra, papel o tijera, atrapadas, duelos de baile o pelota. Si los dos juegan, escuchan música o ven algo a la vez, sus chibis también. No interrumpen mientras estudias.", "Rock, paper, scissors, tag, dance-offs or ball. If you are both gaming, listening to music or watching something, your chibis join in. They never interrupt while you study.", "じゃんけん、鬼ごっこ、ダンスバトル、ボール遊び。二人とも同時にゲーム・音楽・動画を楽しんでいると、ちびたちも一緒に楽しみます。勉強中は邪魔しません。"),
    ("Té", "Tea", "お茶"),
    ("character.toml tiene un error: {0}", "character.toml has an error: {0}", "character.toml にエラーがあります：{0}"),
    ("No se pudo leer character.toml: {0}", "Couldn't read character.toml: {0}", "character.toml を読み込めませんでした：{0}"),
    ("No se pudo crear la copia: {0}", "Couldn't create the backup: {0}", "バックアップを作成できませんでした：{0}"),
    ("No se pudo guardar character.toml: {0}", "Couldn't save character.toml: {0}", "character.toml を保存できませんでした：{0}"),
    ("«{0}» tiene cambios sin guardar. Guárdalos o descártalos primero.", "“{0}” has unsaved changes. Save or discard them first.", "「{0}」に未保存の変更があります。先に保存または破棄してください。"),
    ("Procesando imagen…", "Processing image…", "画像を処理中…"),
    ("Ajusta textos, poses y animaciones", "Adjust texts, poses and animations", "セリフ・ポーズ・アニメーションを調整"),
    ("Elige un personaje de la galería para editarlo.", "Choose a character from the gallery to edit it.", "ギャラリーから編集するキャラクターを選んでください。"),
    ("Ir a la galería", "Go to the gallery", "ギャラリーへ"),
    ("Cambios sin guardar", "Unsaved changes", "未保存の変更があります"),
    ("Todo guardado", "All saved", "すべて保存済み"),
    ("Exportar .chibipack", "Export .chibipack", ".chibipack をエクスポート"),
    ("Guarda los cambios antes de exportar", "Save your changes before exporting", "エクスポートの前に変更を保存してください"),
    ("Datos", "Details", "情報"),
    ("Frases", "Phrases", "セリフ"),
    ("Poses y animación", "Poses and animation", "ポーズとアニメ"),
    ("Nombre", "Name", "名前"),
    ("Autor", "Author", "作者"),
    ("Versión", "Version", "バージョン"),
    ("Descripción", "Description", "説明"),
    ("Tamaño inicial", "Initial size", "初期サイズ"),
    ("Altura mínima para reaccionar a una caída", "Minimum height to react to a fall", "落下に反応する最低の高さ"),
    ("La reacción se activa al añadir frases de «Caída alta» o una animación para esa pose.", "The reaction turns on when you add “High fall” phrases or an animation for that pose.", "「高所からの落下」のセリフか、そのポーズのアニメーションを追加すると反応するようになります。"),
    ("Quitar", "Remove", "削除"),
    ("Sin frases: el chibi no dirá nada en este momento.", "No phrases: the chibi won't say anything at this moment.", "セリフなし：この場面では何も話しません。"),
    ("Añadir frase", "Add phrase", "セリフを追加"),
    ("• tiene imagen propia; el resto usa una pose parecida.", "• has its own image; the others use a similar pose.", "• は専用の画像あり。それ以外は似たポーズを使います。"),
    ("Quitar el fondo blanco de la imagen", "Remove the image's white background", "画像の白い背景を消す"),
    ("Reemplazar imagen", "Replace image", "画像を差し替え"),
    ("Subir imagen", "Add image", "画像を追加"),
    ("Animación de varios cuadros", "Multi-frame animation", "複数フレームのアニメーション"),
    ("Velocidad", "Speed", "速度"),
    ("Añadir cuadro", "Add frame", "フレームを追加"),
    ("Bajar", "Down", "下へ"),
    ("Subir", "Up", "上へ"),
    ("Añade al menos dos cuadros para que se mueva.", "Add at least two frames so it moves.", "動かすには2フレーム以上追加してください。"),
    ("El personaje necesita un nombre", "The character needs a name", "キャラクターに名前を付けてください"),
    ("No se pudo guardar el sprite: {0}", "Couldn't save the sprite: {0}", "スプライトを保存できませんでした：{0}"),
    ("No se pudo leer la imagen {0}: {1}", "Couldn't read the image {0}: {1}", "画像 {0} を読み込めませんでした：{1}"),

    // ---- Creator ----
    ("Alegre", "Cheerful", "元気"),
    ("Tsundere", "Tsundere", "ツンデレ"),
    ("Relajada", "Chill", "のんびり"),
    ("No se pudo leer la carpeta: {0}", "Couldn't read the folder: {0}", "フォルダーを読み込めませんでした：{0}"),
    ("No se puede escribir en {0}: {1}", "Can't write to {0}: {1}", "{0} に書き込めません：{1}"),
    ("No se pudo guardar {0}.png: {1}", "Couldn't save {0}.png: {1}", "{0}.png を保存できませんでした：{1}"),
    ("Ya existe un personaje con el id «{0}»", "A character with the id “{0}” already exists", "ID「{0}」のキャラクターはすでに存在します"),
    ("No se pudo crear el personaje: {0}", "Couldn't create the character: {0}", "キャラクターを作成できませんでした：{0}"),
    ("Anónimo", "Anonymous", "名無しさん"),
    ("Ninguna imagen tiene nombre de pose (idle.png, wave.png, dance_1.png…)", "No image is named after a pose (idle.png, wave.png, dance_1.png…)", "ポーズ名の付いた画像がありません (idle.png、wave.png、dance_1.png…)"),
    ("{0} imágenes añadidas", "{0} images added", "画像を{0}枚追加しました"),
    (", {0} ignoradas por su nombre", ", {0} skipped because of their name", "（{0}枚は名前が合わないため除外）"),
    ("{0} dibujo(s) añadidos", "{0} drawing(s) added", "絵を{0}枚追加しました"),
    ("Asistente guiado en 3 pasos — sin código ni terminal", "A guided 3-step wizard — no code, no terminal", "3ステップのかんたんガイド — コードもターミナルも不要"),
    ("1. Identidad", "1. Identity", "1. プロフィール"),
    ("2. Dibujos y fondo", "2. Drawings and background", "2. 絵と背景"),
    ("3. Vista previa", "3. Preview", "3. プレビュー"),
    ("Paso 1 · Dale identidad a tu chibi", "Step 1 · Give your chibi an identity", "ステップ1 · ちびキャラのプロフィール"),
    ("Ponle un nombre y elige su estilo de frases. Podrás personalizar cada frase luego en el Editor.", "Give it a name and choose how it talks. You can customize every phrase later in the Editor.", "名前を付けて、話し方を選びましょう。セリフは後からエディターで自由に変更できます。"),
    ("Nombre del personaje", "Character name", "キャラクターの名前"),
    ("Autor (opcional)", "Author (optional)", "作者 (任意)"),
    ("Descripción corta (opcional)", "Short description (optional)", "短い説明 (任意)"),
    ("Personalidad inicial", "Starting personality", "最初の性格"),
    ("Id de carpeta", "Folder id", "フォルダー ID"),
    ("Escribe un nombre para continuar.", "Type a name to continue.", "続けるには名前を入力してください。"),
    ("Siguiente: Añadir dibujos →", "Next: Add drawings →", "次へ：絵を追加 →"),
    ("Paso 2 · Añade tus dibujos y limpia el fondo", "Step 2 · Add your drawings and clean the background", "ステップ2 · 絵を追加して背景をきれいに"),
    ("Arrastra imágenes aquí (PNG, JPG o WebP), elige una carpeta completa o asigna poses una por una. Solo «Reposo (idle)» es obligatoria.", "Drop images here (PNG, JPG or WebP), choose a whole folder or set poses one by one. Only “Idle” is required.", "ここに画像 (PNG・JPG・WebP) をドロップするか、フォルダーごと選ぶか、ポーズを1つずつ設定してください。必須は「待機 (idle)」だけです。"),
    ("Importar carpeta completa", "Import a whole folder", "フォルダーごとインポート"),
    ("Carpeta con dibujos", "Folder with drawings", "絵の入ったフォルダー"),
    ("Poses recomendadas", "Recommended poses", "おすすめのポーズ"),
    ("Lista", "Ready", "準備OK"),
    ("Obligatoria", "Required", "必須"),
    ("Opcional", "Optional", "任意"),
    ("Cambiar", "Change", "変更"),
    ("Imágenes cargadas ({0})", "Loaded images ({0})", "読み込んだ画像 ({0})"),
    ("Quitar fondos blancos automáticamente y centrar a 512×512", "Remove white backgrounds automatically and center at 512×512", "白い背景を自動で消して 512×512 の中央に配置する"),
    ("← Anterior", "← Back", "← 戻る"),
    ("Ver vista previa →", "See preview →", "プレビューを見る →"),
    ("Limpiar y ver vista previa →", "Clean and see preview →", "背景を消してプレビュー →"),
    ("Limpiando fondo y preparando sprites…", "Cleaning backgrounds and preparing sprites…", "背景を消してスプライトを準備中…"),
    ("Añade al menos la pose «Reposo (idle)».", "Add at least the “Idle” pose.", "少なくとも「待機 (idle)」ポーズを追加してください。"),
    ("Paso 3 · Vista previa y activar", "Step 3 · Preview and activate", "ステップ3 · プレビューして完成"),
    ("Así se verá tu personaje ya recortado y centrado. Si todo se ve bien, créalo y aparecerá en tu escritorio.", "This is your character, cropped and centered. If it looks good, create it and it will appear on your desktop.", "切り抜いて中央に配置した姿です。問題なければ作成しましょう。デスクトップに現れます。"),
    ("Escribe un nombre para el personaje.", "Type a name for the character.", "キャラクターの名前を入力してください。"),
    ("← Volver a dibujos", "← Back to drawings", "← 絵に戻る"),
    ("Crear y activar en mi escritorio", "Create and show on my desktop", "作成してデスクトップに表示"),
    ("¡Creado y activo!", "Created and active!", "作成完了！"),
    ("{0} ya está en tu escritorio y galería", "{0} is now on your desktop and in your gallery", "{0} がデスクトップとギャラリーに加わりました"),
    ("Compartir como .chibipack", "Share as .chibipack", ".chibipack として共有"),
    ("Editar frases y animaciones", "Edit phrases and animations", "セリフとアニメーションを編集"),
    ("Crear otro", "Create another", "もう1つ作成"),

    // ---- Errors ----
    ("No se pudo leer settings.json: {0}", "Couldn't read settings.json: {0}", "settings.json を読み込めませんでした：{0}"),
    ("No se pudo guardar settings.json: {0}", "Couldn't save settings.json: {0}", "settings.json を保存できませんでした：{0}"),
    ("ya está abierto", "it is already open", "すでに起動しています"),
    ("ya está abierto, pero no responde: {0}", "it is already open but not responding: {0}", "すでに起動していますが、応答がありません：{0}"),
    ("No se pudo cerrar el chibi que ya estaba en pantalla", "Couldn't close the chibi that was already on screen", "画面にいるちびキャラを終了できませんでした"),
    ("El chibi no llegó a iniciarse", "The chibi didn't start", "ちびキャラが起動しませんでした"),
    ("No se pudo abrir Chibi Companion: {0}", "Couldn't open Chibi Companion: {0}", "Chibi Companion を開けませんでした：{0}"),
    ("Enlace de descarga no válido", "Invalid download link", "ダウンロードリンクが無効です"),
    ("No se pudo abrir el navegador: {0}", "Couldn't open the browser: {0}", "ブラウザーを開けませんでした：{0}"),
    ("No se pudo leer la carpeta sprites/: {0}", "Couldn't read the sprites/ folder: {0}", "sprites/ フォルダーを読み込めませんでした：{0}"),
    ("No se pudo guardar el .chibipack: {0}", "Couldn't save the .chibipack: {0}", ".chibipack を保存できませんでした：{0}"),
    ("No se pudo instalar en {0}: {1}", "Couldn't install in {0}: {1}", "{0} にインストールできませんでした：{1}"),
    ("ID no válido «{0}»: usa letras, números, guiones (máx. 64)", "Invalid id “{0}”: use letters, numbers and hyphens (64 at most)", "ID「{0}」は使えません。半角の英字・数字・ハイフンで64文字以内にしてください"),
    ("No se pudo abrir: {0}", "Couldn't open it: {0}", "開けませんでした：{0}"),
    ("No es un .chibipack válido: {0}", "Not a valid .chibipack: {0}", "有効な .chibipack ではありません：{0}"),
    ("Demasiados archivos (máximo {0})", "Too many files ({0} at most)", "ファイルが多すぎます (最大{0}個)"),
    ("Enlace simbólico no permitido: {0}", "Symbolic links are not allowed: {0}", "シンボリックリンクは使えません：{0}"),
    ("Archivo no permitido en el pack: {0}", "File not allowed in the pack: {0}", "パックに含められないファイルです：{0}"),
    ("El pack supera 64 MiB descomprimido", "The pack is larger than 64 MiB uncompressed", "パックの展開後サイズが 64 MiB を超えています"),
    ("Falta pack_meta.json", "pack_meta.json is missing", "pack_meta.json がありません"),
    ("Versión de formato {0} no compatible", "Unsupported format version {0}", "形式バージョン {0} には対応していません"),
    ("El pack está dañado: la firma SHA-256 no coincide", "The pack is damaged: its SHA-256 doesn't match", "パックが破損しています：SHA-256 が一致しません"),
    ("El número de sprites no coincide con pack_meta.json", "The number of sprites doesn't match pack_meta.json", "スプライトの数が pack_meta.json と一致しません"),
    ("Falta el sprite obligatorio sprites/idle.png", "The required sprite sprites/idle.png is missing", "必須スプライト sprites/idle.png がありません"),
    ("Nombre de sprite repetido: {0}", "Repeated sprite name: {0}", "スプライト名が重複しています：{0}"),
    ("Imagen no válida {0}: {1}", "Invalid image {0}: {1}", "画像 {0} が無効です：{1}"),
    ("Imagen demasiado grande: {0} ({1}×{2})", "Image too large: {0} ({1}×{2})", "画像が大きすぎます：{0} ({1}×{2})"),
    ("Falta character.toml", "character.toml is missing", "character.toml がありません"),
    ("character.toml no válido: {0}", "Invalid character.toml: {0}", "character.toml が無効です：{0}"),
    ("Ruta no permitida en character.toml: {0}", "Path not allowed in character.toml: {0}", "character.toml に使えないパスがあります：{0}"),
    ("La descarga está dañada (SHA-256 no coincide). No se cambió nada.", "The download is damaged (SHA-256 doesn't match). Nothing was changed.", "ダウンロードが破損しています (SHA-256 不一致)。何も変更していません。"),
    ("{0} no incluye {1}. No se cambió nada.", "{0} doesn't include {1}. Nothing was changed.", "{0} に {1} がありません。何も変更していません。"),
    ("Tamaño inesperado de {0}", "Unexpected size of {0}", "{0} のサイズが想定と異なります"),
    ("{0} es más grande de lo anunciado", "{0} is larger than announced", "{0} が公表サイズより大きくなっています"),
    ("No se pudo guardar la descarga: {0}", "Couldn't save the download: {0}", "ダウンロードを保存できませんでした：{0}"),
    ("La descarga se interrumpió. Inténtalo de nuevo.", "The download was interrupted. Try again.", "ダウンロードが中断されました。もう一度お試しください。"),
    ("No se pudo preparar la actualización: {0}", "Couldn't prepare the update: {0}", "アップデートを準備できませんでした：{0}"),
    ("No se pudo abrir la actualización: {0}", "Couldn't open the update: {0}", "アップデートを開けませんでした：{0}"),
    ("no contiene el programa", "it doesn't contain the program", "プログラムが含まれていません"),
    ("tar terminó con error", "tar failed", "tar がエラーで終了しました"),
    ("Ruta de instalación no válida", "Invalid install path", "インストール先のパスが無効です"),
    ("{0} no es válido", "{0} is not valid", "{0} が無効です"),
    ("Esta versión no incluye Chibi Studio. No se cambió nada.", "This version doesn't include Chibi Studio. Nothing was changed.", "このバージョンには Chibi Studio が含まれていません。何も変更していません。"),
    ("No se pudo reemplazar el programa: {0}. Se conservó la versión anterior.", "Couldn't replace the program: {0}. The previous version was kept.", "プログラムを置き換えられませんでした：{0}。以前のバージョンのままです。"),
    ("Actualizado, pero no se pudo reiniciar: {0}", "Updated, but it couldn't restart: {0}", "更新しましたが、再起動できませんでした：{0}"),
    ("URL de descarga no válida", "Invalid download URL", "ダウンロード URL が無効です"),
    ("Error de red: {0}", "Network error: {0}", "ネットワークエラー：{0}"),
    ("No se pudo iniciar la descarga", "Couldn't start the download", "ダウンロードを開始できませんでした"),
    ("No se pudo conectar con el servidor", "Couldn't connect to the server", "サーバーに接続できませんでした"),
    ("No se pudo crear la petición de descarga", "Couldn't create the download request", "ダウンロード要求を作成できませんでした"),
    ("Redirección sin destino", "Redirect without a destination", "リダイレクト先がありません"),
    ("El servidor no pudo entregar la descarga", "The server couldn't deliver the download", "サーバーがダウンロードを提供できませんでした"),
    ("El servidor respondió {0}", "The server answered {0}", "サーバーの応答：{0}"),
    ("La descarga apunta a un servidor no permitido", "The download points to a server that isn't allowed", "許可されていないサーバーへのダウンロードです"),
    ("Demasiadas redirecciones", "Too many redirects", "リダイレクトが多すぎます"),
    ("El código de emparejamiento es muy corto (mínimo 16 caracteres).", "The pairing code is too short (at least 16 characters).", "ペアリングコードが短すぎます (16文字以上)。"),
    ("La URL está vacía.", "The URL is empty.", "URL が空です。"),
    ("Por seguridad, las URLs deben empezar con https:// (o webcal://)", "For safety, URLs must start with https:// (or webcal://)", "安全のため、URL は https:// (または webcal://) で始まる必要があります"),
    ("Host no permitido por seguridad (red local/privada bloqueada).", "Host not allowed for safety (local and private networks are blocked).", "安全のため、このホストは使えません (ローカル・プライベートネットワークは禁止)。"),

    // ---- What the companion says ----
    ("¡Nueva versión {0} disponible!", "New version {0} available!", "新しいバージョン {0} が出たよ！"),
    ("¡A enfocarnos!", "Let's focus!", "集中しよう！"),
    ("¡A enfocarnos {0} min!", "Let's focus for {0} min!", "{0}分間、集中しよう！"),
    ("¡Descanso de {0} min!", "{0} min break!", "{0}分休憩しよう！"),
    ("¡Temporizador listo!", "Timer set!", "タイマーをセットしたよ！"),
    ("¡Tiempo en marcha!", "The clock is running!", "計測スタート！"),
    ("¡Tiempo terminado!", "Time's up!", "時間だよ！"),
    ("¡Buen trabajo~!", "Good job~!", "おつかれさま〜！"),
    ("PAUSADO", "PAUSED", "一時停止"),
    ("ENFOQUE", "FOCUS", "集中"),
    ("DESCANSO", "BREAK", "休憩"),
    ("LISTO", "DONE", "完了"),
    ("TEMPORIZADOR", "TIMER", "タイマー"),
    ("TIEMPO", "TIME", "経過時間"),
    ("Ritmo: {0}", "Pace: {0}", "ペース：{0}"),
    ("Sniff... ¿por qué eres así?", "Sniff... why are you like this?", "ぐすん…なんでそんなことするの？"),
    ("¡Ey, me mareaste!", "Hey, you made me dizzy!", "もう、目が回っちゃった！"),
    ("Hoy: {0}", "Today: {0}", "今日：{0}"),
    ("En {0} min: {1}", "In {0} min: {1}", "{0}分後：{1}"),
    ("¡Ahora! {0}", "Now! {0}", "今だよ！{0}"),
    ("{0} personajes cargados", "{0} characters loaded", "キャラクターを{0}体読み込んだよ"),
    ("Tema: {0}", "Theme: {0}", "テーマ：{0}"),
    ("Alarma: {0}", "Alarm: {0}", "アラーム：{0}"),
    ("Gravedad activada", "Gravity on", "重力オン"),
    ("Gravedad desactivada", "Gravity off", "重力オフ"),
    ("¡Inicio automático activado!", "Autostart on!", "自動起動をオンにしたよ！"),
    ("Inicio automático desactivado", "Autostart off", "自動起動をオフにしたよ"),
    ("Buscando a {0}...", "Looking for {0}...", "{0} を探しています…"),
    ("¡Chibi Link reconectando!", "Chibi Link is reconnecting!", "Chibi Link を再接続中！"),
    ("Online pausado (conexión guardada)", "Online paused (connection saved)", "オンラインを一時停止 (接続情報は保存済み)"),
    ("Mensaje enviado~", "Message sent~", "メッセージを送ったよ〜"),
    ("No se pudo enviar (sin red)", "Couldn't send it (no network)", "送れなかった… (ネットワークなし)"),
    ("¡Calendario vinculado!", "Calendar linked!", "カレンダーを連携したよ！"),
    ("¡Archivo .ics importado!", ".ics file imported!", ".ics ファイルを読み込んだよ！"),
    ("¡Fecha guardada!", "Date saved!", "日付を保存したよ！"),
    ("Calendarios .ics limpiados", "Linked calendars removed", "連携カレンダーを解除したよ"),
    ("¡Chibi Link conectado!", "Chibi Link connected!", "Chibi Link につながったよ！"),
    ("Espera un momento...", "Wait a moment...", "ちょっと待ってね…"),
    ("¡Sonido personalizado guardado!", "Custom sound saved!", "カスタム音声を保存したよ！"),
    ("Esperando conexión del otro chibi...", "Waiting for the other chibi...", "相手のちびキャラを待っています…"),
    ("Conexión anterior olvidada", "Previous connection forgotten", "前回の接続情報を削除したよ"),

    // ---- Activities: Chibi Link always sends them in Spanish, translated when shown ----
    ("En Pomodoro (No molestar)", "In a Pomodoro (Do not disturb)", "ポモドーロ中 (おやすみモード)"),
    ("En descanso de Pomodoro", "On a Pomodoro break", "ポモドーロ休憩中"),
    ("Con temporizador activo", "Timer running", "タイマー作動中"),
    ("Estudiando con cronómetro", "Studying with a stopwatch", "ストップウォッチで勉強中"),
    ("Jugando", "Gaming", "ゲーム中"),
    ("Escuchando música", "Listening to music", "音楽を聴いています"),
    ("Viendo algo", "Watching something", "動画を視聴中"),
    ("Chateando", "Chatting", "チャット中"),
    ("Estudiando / Trabajando", "Studying / Working", "勉強・作業中"),
    ("Tomando una siestita", "Taking a nap", "お昼寝中"),
    ("Bailando", "Dancing", "ダンス中"),
    ("Disponible", "Available", "オンライン"),
    ("Estudiando", "Studying", "勉強中"),
    ("Descanso", "Break", "休憩中"),
    ("Temporizador", "Timer", "タイマー"),
    ("Siesta", "Nap", "お昼寝"),
    ("Amigo", "Friend", "友だち"),

    // ---- Companion menus ----
    ("Cambiar personaje", "Change character", "キャラクターを変更"),
    ("Estudio y reloj", "Study and timers", "勉強とタイマー"),
    ("Tema y paleta", "Theme and palette", "テーマと配色"),
    ("Gestos y poses", "Gestures and poses", "しぐさとポーズ"),
    ("Tamaño del chibi", "Chibi size", "ちびキャラのサイズ"),
    ("Tamaño: {0} px", "Size: {0} px", "サイズ：{0} px"),
    ("Gravedad: Sí", "Gravity: On", "重力：オン"),
    ("Gravedad: No", "Gravity: Off", "重力：オフ"),
    ("Auto-inicio: Sí", "Autostart: On", "自動起動：オン"),
    ("Auto-inicio: No", "Autostart: Off", "自動起動：オフ"),
    ("Volver a la esquina", "Back to the corner", "すみっこに戻る"),
    ("Salir", "Quit", "終了"),
    ("< Volver", "< Back", "< 戻る"),
    ("Recargar personajes", "Reload characters", "キャラクターを再読み込み"),
    ("Pomodoro (Enfoque + DND)", "Pomodoro (Focus + DND)", "ポモドーロ (集中＋通知オフ)"),
    ("Cronómetro", "Stopwatch", "ストップウォッチ"),
    ("Reanudar", "Resume", "再開"),
    ("Reiniciar", "Restart", "リセット"),
    ("Detener estudio", "Stop studying", "勉強モードを終了"),
    ("Saludar", "Wave", "手を振る"),
    ("Bailar", "Dance", "踊る"),
    ("Modo gamer", "Gamer mode", "ゲームモード"),
    ("Iniciar ({0} / {1} min)", "Start ({0} / {1} min)", "開始 ({0} / {1} 分)"),
    ("Corto (15 / 3 min)", "Short (15 / 3 min)", "短め (15 / 3 分)"),
    ("Clásico (25 / 5 min)", "Classic (25 / 5 min)", "定番 (25 / 5 分)"),
    ("Intenso (50 / 10 min)", "Intense (50 / 10 min)", "じっくり (50 / 10 分)"),
    ("Personalizar tiempos...", "Customize times...", "時間をカスタマイズ..."),
    ("5 minutos", "5 minutes", "5分"),
    ("10 minutos", "10 minutes", "10分"),
    ("15 minutos", "15 minutes", "15分"),
    ("30 minutos", "30 minutes", "30分"),
    ("Tiempo personalizado...", "Custom time...", "時間を指定..."),
    ("Cronómetro (00:00)", "Stopwatch (00:00)", "ストップウォッチ (00:00)"),
    ("Pausar (o clic en el chibi)", "Pause (or click the chibi)", "一時停止 (ちびキャラをクリックでも可)"),
    ("Reanudar (o clic en el chibi)", "Resume (or click the chibi)", "再開 (ちびキャラをクリックでも可)"),
    ("Reiniciar reloj", "Restart the clock", "時計をリセット"),
    ("Cerrar modo estudio", "Close study mode", "勉強モードを閉じる"),
    ("Modo No Molestar en Pomodoro", "Do Not Disturb during Pomodoro", "ポモドーロ中は通知をオフ"),
    ("Ver próximos eventos", "See upcoming events", "今後の予定を見る"),
    ("Recordatorios activos", "Reminders on", "リマインダーを有効にする"),
    ("Conectado (esperando amigo...)", "Connected (waiting for a friend...)", "接続済み (友だちを待っています...)"),
    ("Apagado (último: {0})", "Off (last: {0})", "オフ (前回：{0})"),
    ("Desconectado (sin tráfico)", "Disconnected (no traffic)", "未接続 (通信なし)"),
    ("Encender online (última conexión)", "Go online (last connection)", "オンラインにする (前回の接続)"),
    ("Enviar mensaje al otro chibi...", "Send the other chibi a message...", "相手のちびキャラにメッセージ..."),
    ("Generar código nuevo...", "Generate a new code...", "新しいコードを生成..."),
    ("Olvidar última conexión", "Forget the last connection", "前回の接続情報を削除"),
    ("Muy feliz", "Very happy", "とてもうれしい"),
    ("Guiño / pose coqueta", "Wink / flirty pose", "ウインク / おちゃめポーズ"),
    ("Sonrojarse (tímida)", "Blush (shy)", "照れる"),
    ("Hacer puchero", "Pout", "ふくれる"),
    ("Tomar té", "Drink tea", "お茶を飲む"),
    ("Comer galleta", "Eat a cookie", "クッキーを食べる"),
    ("Tomar siestita", "Take a nap", "お昼寝する"),
    ("Pequeña (145 px)", "Small (145 px)", "小 (145 px)"),
    ("Mediana (190 px)", "Medium (190 px)", "中 (190 px)"),
    ("Grande (235 px)", "Large (235 px)", "大 (235 px)"),
    ("Extra grande (285 px)", "Extra large (285 px)", "特大 (285 px)"),
    ("Sonidos y alarmas", "Sounds and alarms", "サウンドとアラーム"),
    ("Detectar música", "Detect music", "音楽を検出"),
    ("Detectar juegos, series y estudio", "Detect games, shows and study", "ゲーム・動画・勉強を検出"),
    ("Movimiento automático", "Move by itself", "自動で動く"),
    ("Siempre encima", "Always on top", "常に手前に表示"),
    ("Gravedad al borde", "Gravity to the edge", "画面の下に落ちる重力"),
    ("Mensajitos bonitos", "Cute little messages", "かわいいひとこと"),
    ("Tamaño", "Size", "サイズ"),
    ("Despedirse y cerrar", "Say goodbye and close", "お別れして閉じる"),
    ("Responder a {0}...", "Reply to {0}...", "{0} に返信..."),
    ("Traer junto a mi chibi", "Bring next to my chibi", "自分のちびキャラのそばに呼ぶ"),
    ("Desconectar Chibi Link", "Disconnect Chibi Link", "Chibi Link を切断"),
    ("Chibi Companion — {0} (Clic derecho para menú)", "Chibi Companion — {0} (right-click for menu)", "Chibi Companion — {0} (右クリックでメニュー)"),

    // ---- Companion dialogs (Windows) ----
    ("Entendido", "Got it", "OK"),
    ("Cancelar", "Cancel", "キャンセル"),
    ("Personalizar Pomodoro", "Customize Pomodoro", "ポモドーロをカスタマイズ"),
    ("Define tus minutos de enfoque y descanso. Se guardan automáticamente.", "Set your focus and break minutes. They are saved automatically.", "集中と休憩の時間 (分) を設定します。自動で保存されます。"),
    ("Minutos de enfoque (1–180):", "Focus minutes (1–180):", "集中時間・分 (1〜180)："),
    ("Minutos de descanso (1–60):", "Break minutes (1–60):", "休憩時間・分 (1〜60)："),
    ("Iniciar Pomodoro", "Start Pomodoro", "ポモドーロを開始"),
    ("Temporizador personalizado", "Custom timer", "カスタムタイマー"),
    ("Escribe los minutos (ej. 15) o el formato MM:SS (ej. 02:30).", "Type the minutes (e.g. 15) or use MM:SS (e.g. 02:30).", "分 (例：15) または MM:SS 形式 (例：02:30) で入力してください。"),
    ("Duración del temporizador:", "Timer length:", "タイマーの長さ："),
    ("Iniciar", "Start", "開始"),
    ("1. Pulsa «Abrir Google Calendar» para ir directo a tus ajustes.\n2. En el panel izquierdo elige tu calendario y baja a «Integrar el calendario».\n3. Copia «Dirección secreta en formato iCal» y pégala abajo (solo lectura):", "1. Press “Open Google Calendar” to go straight to your settings.\n2. Choose your calendar on the left and scroll down to “Integrate calendar”.\n3. Copy “Secret address in iCal format” and paste it below (read-only):", "1.「Google カレンダーを開く」を押して設定画面へ移動します。\n2. 左側でカレンダーを選び、「カレンダーの統合」まで下へ進みます。\n3.「iCal 形式の非公開 URL」をコピーして下に貼り付けます (読み取り専用)："),
    ("Vincular Google Calendar", "Link Google Calendar", "Google カレンダーを連携"),
    ("Enlace iCal de Google Calendar (https://...basic.ics):", "Google Calendar iCal link (https://...basic.ics):", "Google カレンダーの iCal リンク (https://...basic.ics)："),
    ("Vincular", "Link", "連携"),
    ("Abrir Google Calendar", "Open Google Calendar", "Google カレンダーを開く"),
    ("Compatible con Outlook, Apple iCloud, Nextcloud, Proton, Canvas o Moodle.\nEn Outlook: Configuración → Calendario → Calendarios compartidos → Publicar un calendario (ICS).\nAcepta enlaces https:// y webcal:// (solo lectura, sin contraseñas):", "Works with Outlook, Apple iCloud, Nextcloud, Proton, Canvas or Moodle.\nIn Outlook: Settings → Calendar → Shared calendars → Publish a calendar (ICS).\nAccepts https:// and webcal:// links (read-only, no passwords):", "Outlook、Apple iCloud、Nextcloud、Proton、Canvas、Moodle に対応。\nOutlook の場合：設定 → 予定表 → 共有の予定表 → 予定表を公開する (ICS)。\nhttps:// と webcal:// のリンクが使えます (読み取り専用・パスワード不要)："),
    ("Vincular Outlook / iCloud / otro (.ics)", "Link Outlook / iCloud / other (.ics)", "Outlook / iCloud / その他を連携 (.ics)"),
    ("Enlace del calendario (https:// o webcal://):", "Calendar link (https:// or webcal://):", "カレンダーのリンク (https:// または webcal://)："),
    ("Abrir Outlook", "Open Outlook", "Outlook を開く"),
    ("Archivos de calendario (*.ics)", "Calendar files (*.ics)", "カレンダーファイル (*.ics)"),
    ("Archivos de audio (*.wav;*.mp3;*.wma)", "Audio files (*.wav;*.mp3;*.wma)", "音声ファイル (*.wav;*.mp3;*.wma)"),
    ("Todos los archivos (*.*)", "All files (*.*)", "すべてのファイル (*.*)"),
    ("Seleccionar archivo de calendario (.ics)", "Choose a calendar file (.ics)", "カレンダーファイルを選択 (.ics)"),
    ("Seleccionar sonido personalizado para alarmas", "Choose a custom alarm sound", "カスタムアラーム音を選択"),
    ("Agregar fecha importante", "Add an important date", "大切な日を追加"),
    ("Usa AAAA-MM-DD para una fecha específica o MM-DD para recordatorios anuales (cumpleaños/aniversarios).", "Use YYYY-MM-DD for a specific date or MM-DD for yearly reminders (birthdays/anniversaries).", "特定の日は YYYY-MM-DD、毎年の記念日 (誕生日など) は MM-DD で入力してください。"),
    ("Fecha (AAAA-MM-DD o MM-DD):", "Date (YYYY-MM-DD or MM-DD):", "日付 (YYYY-MM-DD または MM-DD)："),
    ("Título del recordatorio:", "Reminder title:", "リマインダーのタイトル："),
    ("Guardar fecha", "Save date", "日付を保存"),
    ("Comparte este código secreto con tu amigo (Ctrl+C en el campo de abajo) para ver qué está haciendo su chibi y enviarse mensajes privados.", "Share this secret code with your friend (Ctrl+C in the field below) to see what their chibi is doing and send each other private messages.", "この秘密のコードを友だちに共有すると (下の欄で Ctrl+C)、相手のちびキャラの様子を見たり、プライベートメッセージを送り合ったりできます。"),
    ("Conectar con otro PC — Chibi Link", "Connect to another PC — Chibi Link", "別のPCと接続 — Chibi Link"),
    ("Tu apodo visible:", "Your visible nickname:", "表示されるニックネーム："),
    ("Código secreto compartido:", "Shared secret code:", "共有する秘密のコード："),
    ("Conectar", "Connect", "接続"),
    ("El mensaje aparecerá en la burbuja del chibi de {0} (máximo 160 caracteres).", "The message will appear in {0}'s chibi bubble (160 characters at most).", "メッセージは {0} のちびキャラの吹き出しに表示されます (最大160文字)。"),
    ("Enviar mensaje al otro chibi", "Send the other chibi a message", "相手のちびキャラにメッセージを送る"),
    ("Tu mensaje:", "Your message:", "メッセージ："),
    ("Enviar", "Send", "送信"),
    ("tu amigo", "your friend", "友だち"),
    ("Calendario y fechas importantes", "Calendar and important dates", "カレンダーと大切な日"),
    ("Enlace no válido", "Invalid link", "リンクが無効です"),
    ("Formato de fecha inválido", "Invalid date format", "日付の形式が正しくありません"),
    ("Usa AAAA-MM-DD (ej. 2026-08-15) o MM-DD para fechas anuales (ej. 12-25).", "Use YYYY-MM-DD (e.g. 2026-08-15) or MM-DD for yearly dates (e.g. 12-25).", "YYYY-MM-DD (例：2026-08-15)、毎年の日付は MM-DD (例：12-25) で入力してください。"),
    ("Código inválido", "Invalid code", "コードが無効です"),
    ("Seguridad y privacidad de Chibi Link", "Chibi Link security and privacy", "Chibi Link のセキュリティとプライバシー"),
    ("Cómo funciona Chibi Link (100% gratis, rápido y seguro):\n\n• Tiempo real vía WebSocket TLS 1.3 (wss://ntfy.sh): entrega mensajes en ~100–250 ms sin abrir puertos ni exponer jamás tu IP.\n• Cifrado real de extremo a extremo (ChaCha20-Poly1305): cada mensaje y estado se cifra en tu PC antes de salir usando tu código secreto aleatorio de 160 bits.\n• Protección anti-replay + cero mensajes perdidos: nonce único por paquete, cursor automático de reconexión y confirmación real de entrega.\n• Privacidad por diseño: solo comparte estados generales (ej. «Jugando», «En Pomodoro»), nunca títulos de ventanas ni archivos privados.\n• Eficiencia total: 0.00% CPU en reposo; desconectado consume 0 hilos y 0 tráfico de red.",
     "How Chibi Link works (100% free, fast and secure):\n\n• Real time over WebSocket TLS 1.3 (wss://ntfy.sh): delivers messages in ~100–250 ms without opening ports or ever exposing your IP.\n• True end-to-end encryption (ChaCha20-Poly1305): every message and status is encrypted on your PC before it leaves, using your random 160-bit secret code.\n• Replay protection and no lost messages: a unique nonce per packet, an automatic reconnection cursor and real delivery confirmation.\n• Private by design: it only shares general statuses (e.g. “Gaming”, “In a Pomodoro”), never window titles or private files.\n• Fully efficient: 0.00% CPU when idle; while disconnected it uses 0 threads and 0 network traffic.",
     "Chibi Link のしくみ (完全無料・高速・安全)：\n\n• WebSocket TLS 1.3 (wss://ntfy.sh) によるリアルタイム通信：ポート開放も IP の公開もなしに、約100〜250 ms でメッセージが届きます。\n• 本物のエンドツーエンド暗号化 (ChaCha20-Poly1305)：メッセージと状態は、ランダムな160ビットの秘密コードを使い、送信前にあなたのPCで暗号化されます。\n• リプレイ攻撃対策とメッセージ欠落ゼロ：パケットごとに固有の nonce、自動再接続カーソル、確実な配信確認。\n• プライバシー重視の設計：共有するのは大まかな状態 (例：「ゲーム中」「ポモドーロ中」) だけ。ウィンドウ名や個人のファイルは決して送りません。\n• 徹底した省エネ：待機中の CPU は 0.00%。未接続時はスレッドも通信もゼロです。"),
    ("No hay eventos próximos en los siguientes 60 días.\n\nAgrega una URL .ics (Google Calendar, Outlook, iCloud, Nextcloud) o una fecha importante desde el menú.", "There are no events in the next 60 days.\n\nAdd an .ics URL (Google Calendar, Outlook, iCloud, Nextcloud) or an important date from the menu.", "今後60日間に予定はありません。\n\nメニューから .ics の URL (Google カレンダー、Outlook、iCloud、Nextcloud) または大切な日を追加してください。"),
    ("Próximos eventos y fechas importantes:\n\n", "Upcoming events and important dates:\n\n", "今後の予定と大切な日：\n\n"),
    ("HOY", "TODAY", "今日"),
    ("MAÑANA", "TOMORROW", "明日"),
    ("En {0} días ({1}/{2})", "In {0} days ({2}/{1})", "{0}日後 ({2}/{1})"),
    ("• {0} a las {1} — {2}\n", "• {0} at {1} — {2}\n", "• {0} {1} — {2}\n"),

    // ---- Default phrases of a character without its own ----
    ("¡Hola! Agrega personajes en characters/", "Hi! Add characters in characters/", "こんにちは！characters/ にキャラクターを追加してね"),
    ("Clic derecho → Abrir carpeta characters/", "Right-click → Open the characters/ folder", "右クリック → characters/ フォルダーを開く"),
    ("¡Holaa! ¡Ya llegué!", "Hiii! I'm here!", "やっほー！来たよ！"),
    ("¡Holi~! Lista para acompañarte", "Hey hey~! Ready to keep you company", "はろ〜！一緒にいるね"),
    ("¡Hola! Qué gusto verte~", "Hi! So good to see you~", "こんにちは！会えてうれしいな〜"),
    ("¡Adiós~! ¡Nos vemos pronto!", "Bye~! See you soon!", "ばいばい〜！またすぐ会おうね！"),
    ("¡Hasta luego~! ¡Cuídate!", "See you later~! Take care!", "またね〜！元気でね！"),
    ("¡Bye bye~!", "Bye bye~!", "ばいば〜い！"),
    ("¡Holaa~!", "Hiii~!", "やっほ〜！"),
    ("¡Aquí estoy!", "Here I am!", "ここにいるよ！"),
    ("¡Ánimo hoy!", "You've got this today!", "今日もがんばろう！"),
    ("¡Jeje~!", "Hehe~!", "えへへ〜！"),
    ("¡Yaaay!", "Yaaay!", "やったー！"),
    ("¡Tú puedes!", "You can do it!", "きみならできる！"),
    ("¡Con estilo!", "With style!", "キマってるでしょ！"),
    ("Todo bajo control~", "Everything under control~", "ぜんぶおまかせ〜"),
    ("Obvio~ :3", "Obviously~ :3", "とうぜん〜 :3"),
    ("¡A bailar!", "Let's dance!", "踊ろう！"),
    ("¡Vibing~!", "Vibing~!", "ノリノリ〜！"),
    ("¡Ritmito!", "Feel the beat!", "リズムにのって！"),
    ("¡Jeje, cosquillas!", "Hehe, that tickles!", "えへへ、くすぐったい！"),
    ("¡Aww, gracias!", "Aww, thank you!", "わぁ、ありがとう！"),
    ("¡Más mimos~!", "More cuddles~!", "もっとなでて〜！"),
    ("¡Ey, cuidado!", "Hey, careful!", "わっ、気をつけて！"),
    ("¡Estoy volando!", "I'm flying!", "飛んでる！"),
    ("¡Wiii~!", "Wheee~!", "ひゃっほ〜！"),
    ("Mmm... ¡ya desperté!", "Mmm... I'm awake!", "んん…起きたよ！"),
    ("¡Ups, me dormí!", "Oops, I fell asleep!", "あっ、寝ちゃってた！"),
    ("¡Ups, me atrapaste!", "Oops, you caught me!", "あっ、見つかっちゃった！"),
    ("¡Yo no vi nada~!", "I didn't see anything~!", "なにも見てないよ〜！"),
    ("¡Solo miraba un poquito!", "I was only peeking a little!", "ちょっと見てただけ！"),
    ("¡Oye, deja de picarme tanto!", "Hey, stop poking me so much!", "ねえ、つつきすぎ！"),
    ("¡Ya basta, qué travieso!", "Enough, you rascal!", "もうやめて、いたずらっ子！"),
    ("¡Hmph! ¡Me vas a marear!", "Hmph! You'll make me dizzy!", "ふんっ！目が回っちゃうよ！"),
    ("Hmph... no me hagas eso~", "Hmph... don't do that to me~", "むぅ…そんなことしないで〜"),
    ("Mmmph... ¡qué malo!", "Mmmph... so mean!", "むぅ…いじわる！"),
    ("¡Hazme caso bien~!", "Pay attention to me~!", "ちゃんとかまってよ〜！"),
    ("¡Mmm, qué rica galleta!", "Mmm, what a tasty cookie!", "ん〜、このクッキーおいしい！"),
    ("¡Hora de la merienda~!", "Snack time~!", "おやつの時間〜！"),
    ("Un tecito caliente~", "A nice hot tea~", "あったかいお茶〜"),
    ("¡Qué paz y calma~!", "So calm and peaceful~!", "落ち着くなぁ〜！"),
    ("No te acostumbres, solo pasé a vigilar que trabajes.", "Don't get used to it, I only came to make sure you work.", "勘違いしないで。サボってないか見に来ただけだから。"),
    ("Hmph... ya llegué. A lo tuyo.", "Hmph... I'm here. Get on with it.", "ふん…来てあげたわよ。続けて。"),
    ("Me voy. Más te vale descansar.", "I'm leaving. You'd better get some rest.", "帰るわ。ちゃんと休みなさいよ。"),
    ("Hmph... nos vemos luego.", "Hmph... see you later.", "ふん…またね。"),
    ("Nada mal... te doy crédito esta vez.", "Not bad... I'll give you credit this time.", "悪くないわね…今回は認めてあげる。"),
    ("¡Tsk! Quita esa mano... bueno, solo un segundo.", "Tsk! Move that hand... fine, just for a second.", "ちょっと！手をどけて…まあ、少しだけなら。"),
    ("¡Suéltame! ¡No me levantes así!", "Let go! Don't pick me up like that!", "離して！そんなふうに持ち上げないで！"),
    ("¡Tsk! Aterrizaje limpio... pero no vuelvas a soltarme tan alto.", "Tsk! Clean landing... but never drop me from that high again.", "ちっ、着地は完璧…でももう、あんな高さから落とさないで。"),
    ("Hola~ sin prisas, hoy vamos paso a paso.", "Hi~ no rush, one step at a time today.", "やあ〜。今日もゆっくりいこうね。"),
    ("Lista para acompañarte en calma.", "Ready to keep you calm company.", "のんびり一緒にいるね。"),
    ("Descansa bien, nos vemos pronto~", "Rest well, see you soon~", "ゆっくり休んでね。またね〜"),
    ("Qué buen ritmo llevas~", "You're going at a great pace~", "いい調子だね〜"),
    ("Mmm... qué relajante~", "Mmm... so relaxing~", "ん〜…癒やされる〜"),
    ("Oye, despacio que me mareo~", "Hey, slowly, I get dizzy~", "ねえ、ゆっくり…目が回っちゃう〜"),

    // ---- Extensions, Multi-Skin & Chibi Group ----
    ("Extensiones", "Extensions", "拡張機能"),
    ("Actualizar catálogo", "Refresh catalog", "カタログを更新"),
    ("Fuentes de extensiones", "Extension sources", "拡張ソース"),
    ("El catálogo oficial de GitHub Releases siempre está incluido. Puedes añadir más fuentes por URL HTTPS o ruta a un archivo .json.", "The official GitHub Releases catalog is always included. You can add more sources via HTTPS URL or a local .json file path.", "公式の GitHub Releases カタログは常に含まれています。HTTPS URL やローカルの .json ファイルからソースを追加できます。"),
    ("URL HTTPS o archivo local .json", "HTTPS URL or local .json file", "HTTPS URL またはローカル .json ファイル"),
    ("Agregar fuente", "Add source", "ソースを追加"),
    ("Fuente agregada", "Source added", "ソースを追加しました"),
    ("Cargando catálogo de extensiones…", "Loading extension catalog…", "拡張カタログを読み込み中…"),
    ("Este catálogo no tiene personajes todavía.", "This catalog has no characters yet.", "このカタログにはまだキャラクターがありません。"),
    ("{0} skins", "{0} skins", "{0} スキン"),
    ("Actualizar", "Update", "更新"),
    ("«{0}» instalado desde extensiones", "“{0}” installed from extensions", "拡張機能から「{0}」をインストールしました"),
    ("La fuente de extensiones está vacía", "The extension source is empty", "拡張ソースが空です"),
    ("No se pudo descargar el catálogo de extensiones", "Could not download the extension catalog", "拡張カタログをダウンロードできませんでした"),
    ("Solo se permiten catálogos por HTTPS o archivos locales", "Only HTTPS catalogs or local files are allowed", "HTTPS カタログまたはローカルファイルのみ許可されています"),
    ("No se pudo leer el catálogo local: {0}", "Could not read the local catalog: {0}", "ローカルカタログを読み込めませんでした: {0}"),
    ("Catálogo JSON no válido: {0}", "Invalid catalog JSON: {0}", "無効なカタログ JSON です: {0}"),
    ("Esta extensión no tiene enlace de descarga", "This extension has no download link", "この拡張にはダウンロードリンクがありません"),
    ("El archivo descargado supera el tamaño máximo", "The downloaded file exceeds the maximum size", "ダウンロードしたファイルが最大サイズを超えています"),
    ("Solo se permiten descargas seguras por HTTPS", "Only secure HTTPS downloads are allowed", "安全な HTTPS ダウンロードのみ許可されています"),
    ("No se pudo leer el archivo .chibipack: {0}", "Could not read the .chibipack file: {0}", ".chibipack ファイルを読み込めませんでした: {0}"),
    ("La firma SHA-256 de la extensión no coincide", "The extension SHA-256 signature does not match", "拡張の SHA-256 署名が一致しません"),
    ("No se pudo preparar la descarga temporal: {0}", "Could not prepare the temporary download: {0}", "一時ダウンロードを準備できませんでした: {0}"),
    ("No puedes quitar el último personaje instalado", "You cannot remove the last installed character", "最後のキャラクターは削除できません"),
    ("No se encontró el personaje «{0}»", "Character “{0}” was not found", "キャラクター「{0}」が見つかりません"),
    ("No se pudo eliminar «{0}»: {1}", "Could not remove “{0}”: {1}", "「{0}」を削除できませんでした: {1}"),
    ("Original", "Default", "デフォルト"),
    ("Skin", "Skin", "スキン"),
    ("Desinstalar este personaje", "Uninstall this character", "このキャラクターをアンインストール"),
    ("«{0}» eliminado", "“{0}” removed", "「{0}」を削除しました"),
    ("Activa Chibi Link primero", "Enable Chibi Link first", "先に Chibi Link を有効にしてください"),
    ("El mensaje está vacío", "The message is empty", "メッセージが空です"),
    ("No se pudo cifrar el mensaje", "Could not encrypt the message", "メッセージを暗号化できませんでした"),
    ("No se pudo conectar con el servidor de retransmisión", "Could not connect to the relay server", "中継サーバーに接続できませんでした"),
    ("Límite temporal del servidor alcanzado (429). Espera ~{0} min o cambia el servidor en Opciones avanzadas.", "Relay server rate limit reached (429). Wait ~{0} min or switch relay server in Advanced options.", "中継サーバーの一時的な送信上限（429）に達しました。約{0}分待つか、詳細設定で中継サーバーを変更してください。"),
    ("No se pudo enviar el mensaje (HTTP {0})", "Could not send the message (HTTP {0})", "メッセージを送信できませんでした（HTTP {0}）"),
    ("Límite temporal del servidor (429). Espera ~{0} min.", "Relay server rate limit (429). Wait ~{0} min.", "中継サーバーの送信上限（429）。約{0}分お待ちください。"),
    ("Mi sala", "My room", "マイルーム"),
    ("Salas guardadas y favoritos", "Saved rooms & favorites", "保存済みルームとお気に入り"),
    ("Guarda tus salas frecuentes (por ejemplo Pareja o Amigos) para cambiar de sala en 1 clic. Solo te conectas a una sala a la vez.", "Save your frequent rooms (e.g. Partner or Friends) to switch in 1 click. You connect to one room at a time.", "よく使うルーム（恋人や友達など）を保存して1クリックで切り替えられます。接続できるルームは同時に1つです。"),
    ("Nombre de la sala (ej. Pareja, Amigos)", "Room name (e.g. Partner, Friends)", "ルーム名（例：恋人、友達）"),
    ("Guardar sala actual", "Save current room", "現在のルームを保存"),
    ("Sala guardada", "Room saved", "ルームを保存しました"),
    ("Aún no tienes salas guardadas.", "You have no saved rooms yet.", "保存済みのルームはまだありません。"),
    ("Marcar o quitar favorito", "Toggle favorite", "お気に入りの切り替え"),
    ("Activa", "Active", "接続中"),
    ("Conectado a «{0}»", "Connected to “{0}”", "「{0}」に接続しました"),
    ("Sala eliminada", "Room removed", "ルームを削除しました"),
    ("Shhh… me escondí~", "Shhh… I'm hiding~", "しーっ…かくれんぼ中〜"),
    ("¡Me encontraste!", "You found me!", "見つかっちゃった！"),
    ("Escuchando", "Listening", "聴いています"),
    ("Duración de mensajes y notificaciones", "Message & notification duration", "メッセージと通知の表示時間"),
    ("Ajusta cuánto tiempo permanecen en pantalla los globos del chibi y los avisos (los mensajes largos se extienden automáticamente para facilitar la lectura).", "Adjust how long chibi speech bubbles and alerts stay on screen (longer messages automatically extend for comfortable reading).", "ちびの吹き出しや通知が表示される時間を調整します（長いメッセージは読みやすいよう自動で延長されます）。"),
    ("Velocidad de lectura", "Reading speed", "表示時間の倍率"),
    ("Rápido (0.7x)", "Fast (0.7x)", "速め (0.7x)"),
    ("Normal (1.0x)", "Normal (1.0x)", "標準 (1.0x)"),
    ("Cómodo (1.5x)", "Comfortable (1.5x)", "ゆったり (1.5x)"),
    ("Lento (2.0x)", "Slow (2.0x)", "長め (2.0x)"),
    ("Muy lento (2.5x)", "Very slow (2.5x)", "とても長め (2.5x)"),
    ("{0} está escuchando música 🎵", "{0} is listening to music 🎵", "{0} が音楽を聴いています 🎵"),
    ("{0} está viendo un video 🍿", "{0} is watching a video 🍿", "{0} が動画を見ています 🍿"),
    ("{0} está jugando 🎮", "{0} is gaming 🎮", "{0} がゲームをプレイ中です 🎮"),
    ("{0} envió un corazón ❤️", "{0} sent a heart ❤️", "{0} がハートを送りました ❤️"),
    ("{0} te manda ánimos ✨", "{0} cheers you on ✨", "{0} が応援しています ✨"),
    ("{0} te saluda 👋", "{0} waves at you 👋", "{0} が手を振っています 👋"),
    ("Tamaño máximo del grupo (Chibi Group)", "Max group size (Chibi Group)", "グループ最大人数 (Chibi Group)"),
    ("Anunciar cuando un amigo escucha música, ve videos o juega", "Announce when a friend listens to music, watches videos or games", "友達が音楽・動画・ゲームを始めたら通知する"),
    ("Grupo y mensajes", "Group and messages", "グループとメッセージ"),
    ("En línea", "Online", "オンライン"),
    ("Enviar mensaje al grupo", "Send message to the group", "グループにメッセージを送る"),
    ("Mensaje enviado", "Message sent", "メッセージを送信しました"),
    ("👋 Saludar", "👋 Wave", "👋 手を振る"),
    ("❤️ Corazón", "❤️ Heart", "❤️ ハート"),
    ("✨ Ánimos", "✨ Cheer", "✨ 応援"),
    ("Reacción enviada", "Reaction sent", "リアクションを送信しました"),
    ("Mensajes recientes", "Recent messages", "最近のメッセージ"),
    ("¡Bienvenido a Chibi Companion!", "Welcome to Chibi Companion!", "Chibi Companion へようこそ！"),
    ("Elige un nombre o apodo para que tus amigos te reconozcan fácilmente en futuras sesiones de Chibi Link y Chibi Group. Podrás cambiarlo cuando quieras.", "Choose a name or nickname so your friends can easily recognize you in future Chibi Link and Chibi Group sessions. You can change it anytime.", "今後の Chibi Link や Chibi Group のセッションで友だちがすぐ見分けられるように、名前やニックネームを設定しましょう。いつでも変更できます。"),
    ("Tu nombre o apodo", "Your name or nickname", "名前またはニックネーム"),
    ("Guardar y continuar", "Save and continue", "保存して続ける"),
    ("Ahora no", "Not now", "今はしない"),
    ("¡Listo, {0}! Tu apodo ya está guardado", "All set, {0}! Your nickname is saved", "完了です、{0}さん！ニックネームを保存しました"),
    ("por {0}", "by {0}", "{0} 作"),
    ("Tema propio", "Custom theme", "専用テーマ"),
    ("Tema del personaje", "Character theme", "キャラテーマ"),
    ("Tema del personaje: {0}", "Character theme: {0}", "キャラテーマ: {0}"),
    ("Del personaje", "Character", "キャラクター"),
    ("Licencia y permisos", "License & permissions", "ライセンスと利用許諾"),
    ("Selecciona una licencia…", "Select a license…", "ライセンスを選択…"),
    ("Selecciona una licencia para continuar.", "Select a license to continue.", "続けるにはライセンスを選択してください。"),
    ("Uso en app", "In-app use", "アプリ内利用"),
    ("Otras apps", "Other apps", "他アプリ"),
    ("Derivados", "Derivatives", "二次創作・改変"),
    ("Redistribución", "Redistribution", "再配布"),
    ("Comercial", "Commercial", "商用利用"),
    ("CC BY-NC 4.0 (Atribución, no comercial)", "CC BY-NC 4.0 (Attribution, non-commercial)", "CC BY-NC 4.0（表示・非営利）"),
    ("CC BY 4.0 (Uso libre con atribución)", "CC BY 4.0 (Free use with attribution)", "CC BY 4.0（表示ありで自由利用）"),
    ("MIT (Libre y modificable)", "MIT (Free & modifiable)", "MIT（自由に利用・改変可）"),
    ("Solo uso en la app (Todos los derechos reservados)", "In-app use only (All rights reserved)", "アプリ内利用のみ（無断転載・改変禁止）"),
    ("Exclusiva de Vasitos (Solo apps de Vasitos)", "Vasitos Exclusive (Vasitos apps only)", "Vasitos限定（Vasitos公式アプリのみ）"),
    ("Permitido usar, compartir y adaptar dando crédito al autor, sin fines comerciales.", "Allowed to use, share and adapt with author credit, non-commercial only.", "作者表記を条件に、非営利での利用・共有・改変が許可されています。"),
    ("Permitido usar, compartir y adaptar libremente dando crédito al autor.", "Allowed to use, share and adapt freely with author credit.", "作者表記を条件に、自由に利用・共有・改変できます。"),
    ("Licencia MIT: uso, copia, modificación y distribución libres manteniendo el aviso de autoría.", "MIT License: free to use, copy, modify and distribute while keeping the copyright notice.", "MITライセンス：著作権表示を保持すれば、利用・複製・改変・配布が自由です。"),
    ("Permitido usar únicamente dentro de Chibi Companion. Prohibido usar en otras apps, redistribuir o replicar el personaje.", "Allowed only inside Chibi Companion. Using in other apps, redistributing or replicating the character is prohibited.", "Chibi Companion内でのみ利用可能です。他アプリでの利用・再配布・複製は禁止されています。"),
    ("Permitido usar únicamente dentro de aplicaciones oficiales de Vasitos. Prohibido usar en otras apps, redistribuir o replicar el personaje.", "Allowed only inside official Vasitos apps. Using in other apps, redistributing or replicating the character is prohibited.", "Vasitos公式アプリ内でのみ利用可能です。他アプリでの利用・再配布・複製は禁止されています。"),
    ("Actualización disponible para «{0}» (v{1} → v{2})", "Update available for “{0}” (v{1} → v{2})", "「{0}」のアップデートがあります（v{1} → v{2}）"),
    ("Hay {0} actualizaciones de personajes disponibles", "{0} character pack updates available", "{0} 件のキャラクターアップデートがあります"),
    ("«{0}» actualizado a v{1}", "“{0}” updated to v{1}", "「{0}」を v{1} に更新しました"),
    ("Actualizando…", "Updating…", "更新中…"),
    ("Instalado · v{0}", "Installed · v{0}", "導入済み · v{0}"),
    ("Detalles", "Details", "詳細"),
    ("Cerrar", "Close", "閉じる"),
    ("Ir a Extensiones", "Open Extensions", "拡張機能を開く"),
    ("Sin licencia especificada", "No license specified", "ライセンス未指定"),
    ("Tema personalizado (opcional)", "Custom theme (optional)", "カスタムテーマ（任意）"),
    ("Incluir tema propio en este .chibipack", "Include a custom theme in this .chibipack", "この .chibipack に専用テーマを含める"),
    ("Nombre del tema", "Theme name", "テーマ名"),
    ("Fondo:", "Background:", "背景:"),
    ("Acento:", "Accent:", "アクセント:"),
    ("Motivo:", "Motif:", "モチーフ:"),
    ("Ninguno", "None", "なし"),
    ("Pétalos", "Petals", "花びら"),
    ("Flores", "Flowers", "花"),
    ("Hojas", "Leaves", "葉"),
    ("Estrellas", "Stars", "星"),
    ("Corazones", "Hearts", "ハート"),
    ("Destellos", "Sparkles", "きらめき"),
    ("Animar motivo en el fondo", "Animate motif in background", "背景モチーフをアニメーション"),
    ("Iconos:", "Icons:", "アイコン:"),
    ("Estándar", "Standard", "標準"),
    ("Floral", "Floral", "フローラル"),
    ("Bordes:", "Corners:", "角丸:"),
    ("Fuente (opcional):", "Font (optional):", "フォント（任意）:"),
    ("Elegir fuente (.ttf/.otf)", "Choose font (.ttf/.otf)", "フォントを選択 (.ttf/.otf)"),
    ("No se pudo copiar la fuente: {0}", "Could not copy font: {0}", "フォントをコピーできませんでした: {0}"),
    ("Acordes suaves de piano eléctrico estilo lo-fi para estudiar sin sobresaltos.", "Soft lo-fi electric piano chords for calm study sessions.", "落ち着いて集中できる、やさしいローファイ系エレピ和音。"),
    ("Activar clima en el escritorio", "Enable desktop weather", "デスクトップ天気を有効にする"),
    ("Activar recordatorios de bienestar", "Enable wellness reminders", "ウェルネス通知を有効にする"),
    ("Agua (min):", "Water (min):", "水分補給（分）:"),
    ("Aplica paletas, motivos animados y tipografías a cualquier chibi. Al cambiar de tema, el anterior se libera de memoria.", "Apply palettes, animated motifs and fonts to any chibi. Switching themes frees the previous one from memory.", "パレット・背景アニメーション・フォントをどのちびにも適用できます。切替時に前のテーマはメモリから解放されます。"),
    ("Archivo .chibisound no válido: {0}", "Invalid .chibisound file: {0}", "無効な .chibisound ファイル: {0}"),
    ("Archivo .chibitheme no válido: {0}", "Invalid .chibitheme file: {0}", "無効な .chibitheme ファイル: {0}"),
    ("Arpegio cristalino y alegre inspirado en notificaciones de anime.", "Bright crystal arpeggio inspired by anime chimes.", "アニメ通知風のきらめくクリスタル・アルペジオ。"),
    ("Avisar contaminación (AQI)", "Alert on air pollution (AQI)", "大気汚染（AQI）を通知"),
    ("Avisar lluvia", "Alert on rain", "雨を通知"),
    ("Avisar sol / UV alto", "Alert on strong sun / high UV", "強い日差し・高UVを通知"),
    ("Bienestar y pausas activas", "Wellness & active breaks", "ウェルネス＆アクティブ休憩"),
    ("Calidad del aire baja hoy (PM2.5 {0}) — mejor ventilar poco y evitar ejercicio afuera.", "Poor air quality today (PM2.5 {0}) — keep windows closed and avoid outdoor exercise.", "今日は空気質が低下しています（PM2.5 {0}）。屋外運動は控えましょう。"),
    ("Ciudad (vacío = ubicación aproximada)", "City (empty = approximate location)", "都市名（空欄＝おおよその現在地）"),
    ("Ciudad del clima actualizada", "Weather city updated", "天気の都市を更新しました"),
    ("Ciudad no encontrada", "City not found", "都市が見つかりませんでした"),
    ("Clima y calidad del aire", "Weather & air quality", "天気と空気質"),
    ("Colecciones de alarmas y pings para Pomodoro, calendario, pausas activas y juguetes. 0 RAM en reposo.", "Alarm and ping packs for Pomodoro, calendar, wellness breaks and toys. 0 idle RAM.", "ポモドーロ・予定・休憩・おもちゃ用の音源パック。待機時RAM消費ゼロ。"),
    ("Consulta clima y contaminación cada 30 min (Open-Meteo, gratis y sin API key). Avisa si hay mucho sol, lluvia o mala calidad del aire.", "Checks weather and air quality every 30 min (Open-Meteo, free, no API key). Alerts for strong sun, rain or pollution.", "30分ごとに天気と空気質を取得（Open-Meteo、無料・APIキー不要）。強い日差し・雨・大気汚染を通知します。"),
    ("Consultar ahora", "Check now", "今すぐ確認"),
    ("Coordenadas no válidas", "Invalid coordinates", "無効な座標です"),
    ("Cuencos armónicos profundos y relajantes para pausas conscientes.", "Deep harmonic singing bowls for mindful breaks.", "深みのある倍音でリラックスできる禅ボウル。"),
    ("Desactivar", "Disable", "無効にする"),
    ("Despejado", "Clear", "晴れ"),
    ("El pack de sonidos supera el tamaño máximo (16 MiB)", "Sound pack exceeds the maximum size (16 MiB)", "サウンドパックが最大サイズ（16 MiB）を超えています"),
    ("El tema supera el tamaño máximo permitido (4 MiB)", "Theme exceeds the maximum allowed size (4 MiB)", "テーマが最大サイズ（4 MiB）を超えています"),
    ("Estiramiento (min):", "Stretch (min):", "ストレッチ（分）:"),
    ("Está lloviendo afuera ({0}°C) — si vas a salir, lleva paraguas.", "It is raining outside ({0}°C) — grab an umbrella if you head out.", "外は雨です（{0}°C）。出かけるときは傘を忘れずに。"),
    ("Estética synthwave oscura con acentos cian/magenta y chispas neón.", "Dark synthwave aesthetic with cyan/magenta accents and neon sparks.", "シアンとマゼンタが映えるダーク・シンセウェーブ風テーマ。"),
    ("Falta soundpack.toml en el archivo", "Missing soundpack.toml in archive", "アーカイブに soundpack.toml がありません"),
    ("Falta theme.toml en el archivo", "Missing theme.toml in archive", "アーカイブに theme.toml がありません"),
    ("Fanfarria estilo consola clásica de 8 bits para victorias y pomodoros.", "Classic 8-bit console fanfare for wins and Pomodoros.", "勝利やポモドーロにぴったりな8ビット風ファンファーレ。"),
    ("Fuente del tema no válida", "Invalid theme font", "無効なテーマフォントです"),
    ("Guardar ciudad", "Save city", "都市を保存"),
    ("Hace frío afuera ({0}°C) — abrígate bien si vas a salir.", "It is cold outside ({0}°C) — bundle up if you go out.", "外は寒いです（{0}°C）。暖かくして出かけてね。"),
    ("Hace mucho sol hoy (UV {0}, {1}°C) — ponte bloqueador y toma agua.", "Strong sun today (UV {0}, {1}°C) — wear sunscreen and stay hydrated.", "今日は日差しが強いです（UV {0}、{1}°C）。日焼け止めと水分補給を！"),
    ("Hay contaminación en el aire hoy (AQI {0}) — evita esfuerzo afuera y cierra ventanas.", "High air pollution today (AQI {0}) — avoid outdoor exertion and close windows.", "今日は大気汚染が高めです（AQI {0}）。屋外での激しい運動は控えて窓を閉めましょう。"),
    ("Hielo nórdico con azules cristalinos y destellos invernales.", "Nordic frost palette with icy blues and winter sparkles.", "澄んだ氷ブルーと冬のきらめきの北欧テーマ。"),
    ("ID de pack de sonidos no válido", "Invalid sound pack ID", "無効なサウンドパックIDです"),
    ("ID de tema no válido", "Invalid theme ID", "無効なテーマIDです"),
    ("Importar .chibisound", "Import .chibisound", ".chibisound を読み込む"),
    ("Importar .chibitheme", "Import .chibitheme", ".chibitheme を読み込む"),
    ("Importar pack de sonidos", "Import sound pack", "サウンドパックを読み込む"),
    ("Importar tema independiente", "Import standalone theme", "独立テーマを読み込む"),
    ("Indica tu ciudad para consultar el clima", "Enter your city to check the weather", "天気を確認するには都市名を入力してください"),
    ("Instalado", "Installed", "導入済み"),
    ("Lanza una pelotita, una galleta, un ovillo o una regadera desde el menú clic derecho de tu chibi (Juguetes y juegos) para que corra a atraparlos.", "Toss a ball, cookie, yarn ball or watering can from your chibi's right-click menu (Toys & games) and watch them chase it.", "ちびの右クリックメニュー（おもちゃ＆ミニ遊び）からボール、クッキー、毛糸玉、じょうろを投げて遊べます。"),
    ("Lanzar galleta", "Toss cookie", "クッキーを投げる"),
    ("Lanzar pelotita", "Toss ball", "ボールを投げる"),
    ("Celebrar mi cumpleaños", "Celebrate my birthday", "誕生日をお祝いしてもらう"),
    ("Día:", "Day:", "日："),
    ("Mes:", "Month:", "月："),
    ("Lanzar ovillo", "Toss yarn ball", "毛糸玉を投げる"),
    ("Lanzar regadera", "Toss watering can", "じょうろを投げる"),
    ("¡Ups! Me enredé con el ovillo", "Oops! I got tangled in the yarn", "わわっ、毛糸に絡まっちゃった！"),
    ("¡A regar las plantitas!", "Time to water the plants!", "お花に水をあげよう！"),
    ("¡{0} lanzó un ovillo!", "{0} tossed a yarn ball!", "{0} が毛糸玉を投げたよ！"),
    ("¡{0} trajo la regadera!", "{0} brought the watering can!", "{0} がじょうろを持ってきたよ！"),
    ("¡Desenrédalo conmigo!", "Help me untangle it!", "いっしょにほどこう！"),
    ("¡Las flores te lo agradecen!", "The flowers thank you!", "お花たちもよろこんでるよ！"),
    ("Juguetes y juegos", "Toys & games", "おもちゃ＆ミニ遊び"),
    ("¡{0} lanzó la pelotita!", "{0} tossed the ball!", "{0} がボールを投げたよ！"),
    ("¡{0} compartió galletas!", "{0} shared cookies!", "{0} がクッキーをくれたよ！"),
    ("¡Pásala para acá!", "Pass it over here!", "こっちにも投げて！"),
    ("¡Yo también quiero galleta!", "I want a cookie too!", "クッキーわたしもほしい！"),
    ("Aviso: Vasitos no se hace responsable del contenido, seguridad o uso de extensiones o enlaces de terceros.", "Disclaimer: Vasitos is not responsible for the content, security, or use of third-party extensions or custom links.", "注意：Vasitosはサードパーティ製の拡張機能や外部リンクの内容・安全性・利用について責任を負いません。"),
    ("Fuente externa: Vasitos no se hace responsable de las extensiones instaladas desde este enlace.", "Third-party source: Vasitos is not responsible for extensions installed from this link.", "外部ソース：このリンクから導入された拡張機能についてVasitosは責任を負いません。"),
    ("Terceros", "Third-party", "サードパーティ"),
    ("Activar atajos de teclado", "Enable keyboard shortcuts", "キーボードショートカットを有効にする"),
    ("Atajos de teclado", "Keyboard shortcuts", "キーボードショートカット"),
    ("Atajos restablecidos", "Shortcuts reset to defaults", "ショートカットを初期化しました"),
    ("Pomodoro (iniciar / pausar)", "Pomodoro (start / pause)", "ポモドーロ（開始／一時停止）"),
    ("Restablecer", "Reset", "初期化"),
    ("Siguiente personaje", "Next character", "次のキャラクター"),
    ("Usa una tecla (A–Z o 0–9) cuando la chibi tiene el foco para lanzar juguetes o acciones sin abrir el menú. Déjalo vacío para desactivar un atajo.", "Press a single key (A–Z or 0–9) while the chibi is focused to toss toys or run actions without opening the menu. Leave blank to disable.", "ちびにフォーカスがあるとき1キー（A–Z / 0–9）でおもちゃやアクションを実行できます。空欄にすると無効になります。"),
    ("1/5 · Galería y skins", "1/5 · Gallery & skins", "1/5 · ギャラリー＆スキン"),
    ("2/5 · Extensiones y módulos", "2/5 · Extensions & modules", "2/5 · 拡張機能＆モジュール"),
    ("3/5 · Crea tu propio chibi", "3/5 · Create your own chibi", "3/5 · オリジナルちび作成"),
    ("4/5 · Chibi Link y juguetes", "4/5 · Chibi Link & toys", "4/5 · Chibi Link＆おもちゃ"),
    ("5/5 · Atajos y rendimiento", "5/5 · Shortcuts & performance", "5/5 · ショートカット＆性能"),
    ("Configura atajos de teclado (B pelotita, G galleta, N personaje, P Pomodoro) y ajusta el consumo de CPU/RAM a tu gusto.", "Customize keyboard shortcuts (B ball, G cookie, N character, P Pomodoro) and tune CPU/RAM usage to your liking.", "キーボードショートカット（B ボール、G クッキー、N キャラ切替、P ポモドーロ）やCPU/RAM消費を自由に調整できます。"),
    ("Conecta con amigos o grupos cifrados E2EE, chatea en vivo y lanza pelotitas o galletas para que todos los chibis jueguen juntos.", "Connect with friends or E2EE groups, chat live, and toss balls or cookies so every chibi plays together.", "友達やE2EEグループとつながり、チャットしたりボールやクッキーを投げてみんなで遊べます。"),
    ("Descarga personajes oficiales, temas independientes, packs de sonidos y activa Bienestar, Clima/AQI o plugins .chibiext.", "Download official characters, standalone themes, sound packs, and enable Wellness, Weather/AQI, or .chibiext plugins.", "公式キャラ・独立テーマ・サウンドパックの導入や、ウェルネス・天気/AQI・.chibiextプラグインを有効化できます。"),
    ("Diseña tu personaje en 3 pasos visuales con limpieza automática de fondo, tema propio, fuente y licencia — sin tocar código.", "Design your character in 3 visual steps with automatic background removal, custom theme, font, and license — no coding needed.", "背景透過・専用テーマ・フォント・ライセンスまで、コード不要の3ステップでオリジナルちびを作成できます。"),
    ("Haz clic en cualquier tarjeta para activar tu chibi, cambia de skin o abre Detalles para ver su tema y licencia.", "Click any card to activate your chibi, switch skins, or open Details to view its theme and license.", "カードをクリックしてちびを切り替え、スキンの変更や「詳細」からテーマ・ライセンスを確認できます。"),
    ("Saltar tour", "Skip tour", "ツアーをスキップ"),
    ("Anterior", "Back", "戻る"),
    ("Siguiente", "Next", "次へ"),
    ("Tour rápido de Chibi Studio", "Chibi Studio Quick Tour", "Chibi Studio クイックツアー"),
    ("¡Empezar!", "Get started!", "はじめよう！"),
    ("Arranca solo la mascota ultraligera en segundo plano (--companion), sin abrir la ventana de Studio.", "Launches only the ultralight companion in the background (--companion), without opening Studio.", "Studioを開かず、超軽量なちび本体（--companion）だけをバックグラウンドで起動します。"),
    ("Chibi Companion se iniciará automáticamente al encender el PC", "Chibi Companion will start automatically when your PC boots", "PC起動時に Chibi Companion を自動起動するようにしました"),
    ("Iniciar al encender el PC", "Start when PC boots", "PC起動時に自動で開始する"),
    ("Inicio del sistema", "System startup", "システム起動"),
    ("No se pudo actualizar el inicio automático del sistema", "Could not update OS autostart setting", "OSの自動起動設定を更新できませんでした"),
    ("Lluvia", "Rain", "雨"),
    ("Mini-interacciones y juguetes", "Mini-interactions & toys", "ミニ遊び＆おもちゃ"),
    ("Nieve", "Snow", "雪"),
    ("No se pudo buscar la ciudad", "Could not look up the city", "都市を検索できませんでした"),
    ("No se pudo consultar el clima", "Could not fetch the weather", "天気を取得できませんでした"),
    ("Noche estrellada en índigo profundo con destellos dorados.", "Deep indigo starry night with warm golden sparkles.", "深いインディゴの星空と金色のきらめき。"),
    ("Nublado", "Cloudy", "くもり"),
    ("Pack de sonidos «{0}» activado", "Sound pack “{0}” enabled", "サウンドパック「{0}」を有効にしました"),
    ("Pack de sonidos «{0}» eliminado", "Sound pack “{0}” removed", "サウンドパック「{0}」を削除しました"),
    ("Pack de sonidos «{0}» importado y activado", "Sound pack “{0}” imported and enabled", "サウンドパック「{0}」を読み込み有効にしました"),
    ("Packs de sonidos", "Sound packs", "サウンドパック"),
    ("Packs de temas independientes", "Standalone theme packs", "独立テーマパック"),
    ("Paleta cálida de cafetería con crema latte, caramelo y hojas suaves.", "Warm café palette with latte cream, caramel and drifting leaves.", "ラテとキャラメル、そよぐ葉の温かなカフェ風テーマ。"),
    ("Partículas de clima", "Weather particles", "天気パーティクル"),
    ("Permitir juguetes en el escritorio", "Allow desktop toys", "デスクトップのおもちゃを有効にする"),
    ("Personajes", "Characters", "キャラクター"),
    ("Pings limpios de interfaz futurista para sesiones gaming o de código.", "Crisp futuristic HUD pings for gaming or coding sessions.", "ゲームや開発に合うシャープな近未来HUDサウンド。"),
    ("Probar", "Preview", "試聴"),
    ("Regla 20-20-20: descansa la vista mirando lejos 20 segundos.", "20-20-20 rule: rest your eyes by looking into the distance for 20 seconds.", "20-20-20ルール：20秒ほど遠くを見て目を休めましょう。"),
    ("Reproducir aviso suave", "Play gentle chime", "やさしい通知音を鳴らす"),
    ("Ruta no permitida dentro del .chibisound", "Disallowed path inside .chibisound", ".chibisound 内に許可されていないパスがあります"),
    ("Ruta no permitida dentro del .chibitheme", "Disallowed path inside .chibitheme", ".chibitheme 内に許可されていないパスがあります"),
    ("Sonidos", "Sounds", "サウンド"),
    ("Tema «{0}» activado", "Theme “{0}” enabled", "テーマ「{0}」を有効にしました"),
    ("Tema «{0}» eliminado", "Theme “{0}” removed", "テーマ「{0}」を削除しました"),
    ("Tema «{0}» importado y activado", "Theme “{0}” imported and enabled", "テーマ「{0}」を読み込み有効にしました"),
    ("Temas", "Themes", "テーマ"),
    ("Tormenta", "Storm", "嵐"),
    ("Tu chibi te recuerda tomar agua, descansar la vista (20-20-20) y estirarte sin interrumpir tus bloques de enfoque.", "Your chibi reminds you to hydrate, rest your eyes (20-20-20) and stretch without interrupting focus blocks.", "集中ブロックを邪魔せず、水分補給・目の休憩・ストレッチをやさしく知らせます。"),
    ("Usando el sonido clásico de Ajustes", "Using classic alarm sound from Settings", "設定の標準アラーム音を使用中"),
    ("Usando el tema del personaje o la paleta base", "Using character theme or base palette", "キャラクターテーマまたは標準パレットを使用中"),
    ("Usar sonido clásico", "Use classic sound", "標準サウンドに戻す"),
    ("Usar sonidos", "Use sounds", "サウンドを使う"),
    ("Usar tema", "Use theme", "テーマを使う"),
    ("Vista 20-20-20 (min):", "Eye rest 20-20-20 (min):", "目の休憩 20-20-20（分）:"),
    ("Volver al tema del personaje", "Back to character theme", "キャラテーマに戻す"),
    ("soundpack.toml no válido: {0}", "Invalid soundpack.toml: {0}", "無効な soundpack.toml: {0}"),
    ("theme.toml no válido: {0}", "Invalid theme.toml: {0}", "無効な theme.toml: {0}"),
    ("¡Hora de tomar agua! Hidrátate un poquito.", "Time for water! Take a quick sip.", "お水の時間だよ！少し水分補給してね。"),
    ("¡La atrapé! ¿Otra vez?", "Caught it! Again?", "キャッチ！もう一回やる？"),
    ("¡Pausa activa! Estira la espalda, el cuello y los hombros.", "Active break! Stretch your back, neck and shoulders.", "アクティブ休憩！背中・首・肩を伸ばそう。"),
    ("Archivo .chibiext no válido: {0}", "Invalid .chibiext file: {0}", "無効な .chibiext ファイル: {0}"),
    ("Aún no hay plugins .chibiext instalados.", "No .chibiext plugins installed yet.", "まだ .chibiext プラグインは導入されていません。"),
    ("El plugin supera el tamaño máximo (2 MiB)", "Plugin exceeds the maximum size (2 MiB)", "プラグインが最大サイズ（2 MiB）を超えています"),
    ("Falta extension.toml en el archivo", "Missing extension.toml in archive", "アーカイブに extension.toml がありません"),
    ("ID de plugin no válido", "Invalid plugin ID", "無効なプラグインIDです"),
    ("Importar .chibiext", "Import .chibiext", ".chibiext を読み込む"),
    ("Importar plugin", "Import plugin", "プラグインを読み込む"),
    ("Plugin «{0}» eliminado", "Plugin “{0}” removed", "プラグイン「{0}」を削除しました"),
    ("Plugin «{0}» importado y activado", "Plugin “{0}” imported and enabled", "プラグイン「{0}」を読み込み有効にしました"),
    ("Plugins", "Plugins", "プラグイン"),
    ("Plugins instalados (.chibiext)", "Installed plugins (.chibiext)", "導入済みプラグイン (.chibiext)"),
    ("Ruta no permitida dentro del .chibiext", "Disallowed path inside .chibiext", ".chibiext 内に許可されていないパスがあります"),
    ("extension.toml no válido: {0}", "Invalid extension.toml: {0}", "無効な extension.toml: {0}"),
    ("Abrir Chibi Studio (Ajustes)", "Open Chibi Studio (Settings)", "Chibi Studio を開く（設定）"),
    ("Activar modelo IA (LLM)", "Enable AI model (LLM)", "AIモデル（LLM）を有効にする"),
    ("Agregar calendario", "Add calendar", "カレンダーを追加"),
    ("Agregar fecha", "Add date", "日付を追加"),
    ("Apagar modo online", "Turn off online mode", "オンラインモードをオフにする"),
    ("Aprender gustos y recuerdos localmente (solo en este PC)", "Learn preferences and memories locally (this PC only)", "好みや記憶をローカルに学習する（このPCのみ）"),
    ("Borrar memoria local", "Clear local memory", "ローカル記憶を消去"),
    ("Calendario vinculado", "Calendar linked", "カレンダーを連携しました"),
    ("Cargar modelos", "Load models", "モデル一覧を取得"),
    ("Comportamiento y tamaño", "Behavior and size", "動作とサイズ"),
    ("Comprobando conexión y modelos IA…", "Checking AI connection and models…", "AI接続とモデル一覧を確認中…"),
    ("Conectado", "Connected", "接続済み"),
    ("Conectado correctamente ({0} modelos): «{1}»", "Connected successfully ({0} models): “{1}”", "接続成功（{0}個のモデル）：「{1}」"),
    ("Conectado correctamente: «{0}»", "Connected successfully: “{0}”", "接続成功：「{0}」"),
    ("Configuración de IA guardada", "AI settings saved", "AI設定を保存しました"),
    ("Configurar Chibi Link en Studio…", "Configure Chibi Link in Studio…", "StudioでChibi Linkを設定…"),
    ("Controles de escritorio y detecciones automáticas del chibi.", "Desktop controls and automatic chibi detections.", "デスクトップ制御とちびの自動検出設定。"),
    ("El modelo IA devolvió una respuesta vacía", "The AI model returned an empty response", "AIモデルから空の応答が返されました"),
    ("Enlace .ics (HTTPS)", ".ics link (HTTPS)", ".ics リンク（HTTPS）"),
    ("Error de conexión", "Connection error", "接続エラー"),
    ("Escribe lo que quieras decirle a tu chibi. Responderá usando tu modelo IA configurado.", "Type anything you want to say to your chibi. It will reply using your configured AI model.", "ちびに話しかけたい内容を入力してください。設定されたAIモデルで返事します。"),
    ("Evento (ej. Cumpleaños)", "Event (e.g. Birthday)", "イベント名（例：誕生日）"),
    ("Fecha importante guardada", "Important date saved", "大切な日を保存しました"),
    ("Filtrar modelo…", "Filter model…", "モデルを絞り込む…"),
    ("Gestionar en Chibi Studio…", "Manage in Chibi Studio…", "Chibi Studioで管理…"),
    ("Gestos rápidos", "Quick gestures", "クイックジェスチャー"),
    ("Guardar IA", "Save AI", "AI設定を保存"),
    ("Hablar con el chibi (IA)...", "Talk to chibi (AI)...", "ちびと話す（AI）..."),
    ("Hablar con {0} (IA)", "Talk to {0} (AI)", "{0}と話す（AI）"),
    ("Ingresa la URL del modelo IA", "Enter the AI model URL", "AIモデルのURLを入力してください"),
    ("Memoria local de IA borrada", "Local AI memory cleared", "ローカルAI記憶を消去しました"),
    ("Modelo (puedes escribir uno o elegir de la lista)", "Model (type a name or pick from the list)", "モデル（直接入力またはリストから選択）"),
    ("Modelos disponibles ({0})", "Available models ({0})", "利用可能なモデル（{0}件）"),
    ("Mostrar mi chibi privado a mis amigos (solo vista en RAM)", "Show my private chibi to friends (view-only in RAM)", "非公開ちびを友達に表示（RAM上のみの閲覧専用）"),
    ("No se pudo crear la petición HTTP", "Could not create HTTP request", "HTTPリクエストを作成できませんでした"),
    ("No se pudo enviar la petición al modelo IA", "Could not send request to the AI model", "AIモデルへのリクエスト送信に失敗しました"),
    ("No se pudo iniciar la conexión HTTP", "Could not start HTTP connection", "HTTP接続を開始できませんでした"),
    ("Ocultar", "Hide", "隠す"),
    ("Pensando…", "Thinking…", "考え中…"),
    ("Personalidad extra (opcional)", "Extra personality (optional)", "追加の性格設定（任意）"),
    ("Por seguridad, solo se permite http:// en localhost/127.0.0.1; usa https:// para APIs externas", "For security, http:// is only allowed on localhost/127.0.0.1; use https:// for external APIs", "安全のため http:// は localhost/127.0.0.1 のみ許可されます。外部APIには https:// を使用してください"),
    ("Reconectar con {0}", "Reconnect to {0}", "{0}に再接続"),
    ("Respuesta JSON no reconocida del modelo IA", "Unrecognized JSON response from the AI model", "AIモデルのJSON応答を解釈できませんでした"),
    ("Si usas un personaje privado o no publicado, tus amigos podrán verlo en su pantalla cifrado E2EE y solo en memoria RAM: nunca se guarda en disco ni pueden quedárselo.", "If you use a private or unpublished character, your friends can see it on their screen via E2EE in RAM only: it is never saved to disk and cannot be kept.", "非公開または未公開のキャラクターでも、E2EE暗号化で友達の画面にRAM上のみで表示できます。ディスクに保存されず、持ち帰ることもできません。"),
    ("Sin respuesta del modelo IA", "No response from the AI model", "AIモデルから応答がありませんでした"),
    ("URL de API (OpenAI-compatible, local o HTTPS)", "API URL (OpenAI-compatible, local or HTTPS)", "API URL（OpenAI互換・ローカルまたはHTTPS）"),
    ("URL de API no válida", "Invalid API URL", "無効なAPI URLです"),
    ("Usa un nombre y fecha válida en formato DD/MM", "Enter a name and valid date in DD/MM format", "イベント名と有効な日付（DD/MM形式）を入力してください"),
    ("Usar IA para los globos de diálogo al interactuar", "Use AI for speech bubbles when interacting", "ふれあい時の吹き出しにAIを使う"),
    ("Vincula enlaces .ics de Google Calendar, Outlook o iCloud, o agrega fechas personales.", "Link .ics feeds from Google Calendar, Outlook, or iCloud, or add personal dates.", "Googleカレンダー・Outlook・iCloudの.icsリンクを連携したり、大切な日を追加できます。"),
    ("+ En pantalla", "+ On screen", "+ 画面に追加"),
    ("✓ En pantalla", "✓ On screen", "✓ 画面に表示中"),
    ("★ Principal", "★ Primary", "★ メイン"),
    ("Chibi principal: representa tu personaje en Chibi Link online", "Primary chibi: represents your character in Chibi Link online", "メインちび：Chibi Link オンラインで表示されるキャラです"),
    ("En pantalla", "On screen", "画面に表示中"),
    ("Hacer Chibi Principal ★", "Set as Primary Chibi ★", "メインちびにする ★"),
    ("Mostrar u ocultar este personaje junto a tu Chibi Principal", "Show or hide this character alongside your Primary Chibi", "メインちびと一緒にこのキャラを表示／非表示にします"),
    ("Multi-Chibi", "Multi-Chibi", "マルチちび"),
    ("Principal", "Primary", "メインにする"),
    ("Principal (Chibi Link): ★ {0} · +{1} extra en pantalla", "Primary (Chibi Link): ★ {0} · +{1} extra on screen", "メイン（Chibi Link）：★ {0} ・ 追加 {1} 体表示中"),
    ("Puedes tener hasta 4 chibis extra a la vez además del principal", "You can have up to 4 extra chibis on screen alongside the primary", "メインに加えて最大4体まで追加ちびを表示できます"),
    ("Quitar de pantalla", "Remove from screen", "画面から外す"),
    ("Quitar extras", "Clear extras", "追加をすべて外す"),
    ("Solo queda el Chibi Principal en pantalla", "Only the Primary Chibi remains on screen", "メインちびのみ画面に残しました"),
    ("«{0}» añadido a la pantalla", "“{0}” added to screen", "「{0}」を画面に追加しました"),
    ("«{0}» quitado de la pantalla", "“{0}” removed from screen", "「{0}」を画面から外しました"),
    ("{0} (Multi-Chibi)", "{0} (Multi-Chibi)", "{0}（マルチちび）"),
    ("{0} ahora es tu Chibi Principal ★", "{0} is now your Primary Chibi ★", "{0} がメインちびになりました ★"),
    ("No oficiales", "Unofficial", "非公式"),
    ("Oficiales", "Official", "公式"),
    ("+ Agregar proveedor compatible con OpenAI", "+ Add OpenAI-compatible provider", "+ OpenAI互換プロバイダーを追加"),
    ("API Key (opcional — déjala vacía para Pollinations o modelos locales)", "API Key (optional — leave empty for Pollinations or local models)", "APIキー（任意・Pollinationsやローカルモデルでは空欄可）"),
    ("API Key (si queda vacía este proveedor se omite sin fallar)", "API Key (if empty, this provider is skipped without failing)", "APIキー（空欄の場合、このプロバイダーはエラーにせずスキップします）"),
    ("Activado · Buscando amigos…", "Enabled · Looking for friends…", "有効 · 友達を探しています…"),
    ("Agua, descansos, estiramientos, clima, calendario y juguetes de escritorio", "Water, breaks, stretches, weather, calendar, and desktop toys", "水分補給・休憩・ストレッチ・天気・カレンダー・デスクトップおもちゃ"),
    ("Bajar prioridad de respaldo", "Lower fallback priority", "フォールバック優先度を下げる"),
    ("Calidad de vida", "Quality of Life", "生活サポート"),
    ("Chibis privados visibles en RAM (E2EE)", "Private chibis visible in RAM (E2EE)", "非公開ちびをRAM上で表示中（E2EE）"),
    ("Compatible con OpenAI", "OpenAI-Compatible", "OpenAI互換"),
    ("Conectado ({0} en línea)", "Connected ({0} online)", "接続中（{0}人オンライン）"),
    ("Conexión y emparejamiento", "Connection & pairing", "接続とペアリング"),
    ("Desactivado", "Disabled", "無効"),
    ("Desactivar Chibi Link", "Disable Chibi Link", "Chibi Linkをオフ"),
    ("Extensiones externas con permisos explícitos (burbujas, poses, partículas, sonidos o juguetes). Bienestar, Clima y Calendario ahora tienen su propio menú «Calidad de vida».", "External extensions with explicit permissions (bubbles, poses, particles, sounds, or toys). Wellness, Weather, and Calendar now live in their own “Quality of Life” tab.", "明示的な権限を持つ外部拡張機能（吹き出し・ポーズ・パーティクル・音・おもちゃ）。健康・天気・カレンダーは専用の「生活サポート」メニューに移動しました。"),
    ("General", "General", "一般"),
    ("Guía interactiva de API keys →", "Interactive API keys guide →", "APIキー設定ガイドを見る →"),
    ("IA y Proveedores", "AI & Providers", "AI・プロバイダー"),
    ("IA y diálogos dinámicos (Multi-proveedor)", "AI & dynamic dialogue (Multi-provider)", "AIと動的セリフ（複数プロバイダー対応）"),
    ("Jugando: {0}", "Playing: {0}", "プレイ中：{0}"),
    ("La API rechazó la API Key. Revísala en Ajustes → IA.", "The API rejected the API Key. Check it in Settings → AI.", "APIキーが拒否されました。設定 → AI を確認してください。"),
    ("La fecha se guarda únicamente en tu PC.", "This date is stored only on your PC.", "日付はこのPC内のみに保存されます。"),
    ("Listo", "Ready", "準備完了"),
    ("No hay proveedores de IA configurados y activos.", "No active configured AI providers.", "有効かつ設定済みのAIプロバイダーがありません。"),
    ("No se pudo conectar con ningún proveedor IA.", "Could not connect to any AI provider.", "どのAIプロバイダーにも接続できませんでした。"),
    ("Nombre del proveedor", "Provider name", "プロバイダー名"),
    ("Organizado por secciones; los cambios se aplican al chibi en ejecución", "Organized by sections; changes apply live to your running chibi", "セクション別に整理されています。変更は起動中のちびに即座に反映されます"),
    ("Personajes, temas independientes, packs de sonidos y plugins (.chibiext)", "Characters, standalone themes, sound packs, and plugins (.chibiext)", "キャラクター・独立テーマ・サウンドパック・プラグイン（.chibiext）"),
    ("Pollinations viene listo por defecto gratis y sin API key. Si un proveedor no está configurado se omite sin fallar, y si uno se agota pasa automáticamente al siguiente en orden de prioridad.", "Pollinations works out of the box for free without an API key. Unconfigured providers are skipped silently, and exhausted providers automatically fall back to the next one in priority order.", "Pollinations はAPIキー不要ですぐに無料利用できます。未設定のプロバイダーはエラーにならずスキップされ、上限に達すると自動的に優先順の次のプロバイダーへ切り替わります。"),
    ("Proveedor sin créditos o en límite gratuito (402/429); se usará el siguiente proveedor disponible.", "Provider out of credits or rate-limited (402/429); falling back to the next available provider.", "クレジット不足または無料上限（402/429）のため、次の利用可能なプロバイダーに切り替えます。"),
    ("Sin configurar", "Not configured", "未設定"),
    ("Sin configurar (opcional): añade tu API Key cuando quieras usarlo.", "Not configured (optional): add your API Key whenever you want to use it.", "未設定（任意）：使いたいときにAPIキーを入力してください。"),
    ("Sonido y alarmas", "Sound & alarms", "サウンド・アラーム"),
    ("Subir prioridad", "Raise priority", "優先度を上げる"),
    ("{0} está jugando {1} 🎮", "{0} is playing {1} 🎮", "{0}さんが「{1}」をプレイ中 🎮"),
    ("{0} proveedores listos", "{0} providers ready", "{0}個のプロバイダーが利用可能"),
    ("¡A jugar {0}! 🎮", "Time to play {0}! 🎮", "{0}で遊ぼう！🎮"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::path::Path;

    /// Source code of every other file, without its tests.
    fn sources(dir: &Path, out: &mut String) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("i18n.rs") {
                let text = std::fs::read_to_string(&path).unwrap().replace('\r', "");
                out.push_str(text.split("#[cfg(test)]\nmod tests").next().unwrap());
            }
        }
    }

    /// Reads a string literal that starts right after its opening quote.
    fn literal(source: &str) -> String {
        let mut out = String::new();
        let mut chars = source.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '"' => break,
                '\\' => match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('\n') => while chars.next_if(|c| c.is_whitespace()).is_some() {},
                    other => out.extend(other),
                },
                c => out.push(c),
            }
        }
        out
    }

    #[test]
    fn code_and_translations_match() {
        let mut code = String::new();
        sources(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut code,
        );
        let known: HashSet<&str> = TEXTS.iter().map(|t| t.0).collect();
        assert_eq!(known.len(), TEXTS.len(), "a text is repeated");

        let mut calls = 0;
        for call in ["tr(", "trf("] {
            for (at, _) in code.match_indices(call) {
                let inside_name = code[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_');
                let argument = code[at + call.len()..].trim_start();
                if let (false, Some(text)) = (inside_name, argument.strip_prefix('"')) {
                    let text = literal(text);
                    assert!(known.contains(text.as_str()), "missing in TEXTS: {text:?}");
                    calls += 1;
                }
            }
        }
        assert!(calls > 400, "only found {calls} calls");

        let literals: HashSet<String> = code
            .match_indices('"')
            .map(|(at, _)| literal(&code[at + 1..]))
            .collect();
        for text in &known {
            assert!(literals.contains(*text), "no longer used: {text:?}");
        }
    }

    #[test]
    fn every_translation_is_complete() {
        for (es, en, ja) in TEXTS {
            for text in [es, en, ja] {
                assert!(!text.trim().is_empty(), "{es:?}");
                for slot in 0..4 {
                    let slot = format!("{{{slot}}}");
                    assert_eq!(es.contains(&slot), text.contains(&slot), "{slot} in {es:?}");
                }
            }
            assert_eq!(es.ends_with('\n'), ja.ends_with('\n'), "{es:?}");
        }
    }

    #[test]
    fn texts_are_translated_and_filled() {
        assert_eq!(tr_in(Lang::Es, "Galería"), "Galería");
        assert_eq!(tr_in(Lang::En, "Galería"), "Gallery");
        assert_eq!(tr_in(Lang::Ja, "Galería"), "ギャラリー");
        assert_eq!(tr_in(Lang::Ja, "Rias"), "Rias");
        // A value that looks like a slot is not replaced again.
        assert_eq!(fill("{1} · {0} {", &[&"{1}", &2]), "2 · {1} {");
    }

    #[test]
    fn system_language_is_detected() {
        for (locale, lang) in [
            ("es_MX.UTF-8", Lang::Es),
            ("es", Lang::Es),
            ("ja_JP.UTF-8", Lang::Ja),
            ("en_US.UTF-8", Lang::En),
            ("et_EE", Lang::En),
            ("C", Lang::En),
            ("", Lang::En),
        ] {
            assert_eq!(from_locale(locale), lang, "{locale}");
        }
        let env = |name: &str| match name {
            "LC_ALL" => Some(String::new()),
            "LC_MESSAGES" => Some("ja_JP".to_string()),
            _ => Some("es_ES".to_string()),
        };
        assert_eq!(pick_locale(env).as_deref(), Some("ja_JP"));
        assert_eq!(from_windows_id(0x080a), Lang::Es);
        assert_eq!(from_windows_id(0x0411), Lang::Ja);
        assert_eq!(from_windows_id(0x0409), Lang::En);
    }
}
