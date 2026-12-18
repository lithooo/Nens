#![allow(dead_code)]
use std::sync::atomic::{AtomicU8, Ordering};
use crate::config::AppLanguage;

static ACTIVE_LANG: AtomicU8 = AtomicU8::new(0);

#[inline]
pub fn set_active_language(lang: AppLanguage) {
    ACTIVE_LANG.store(
        match lang {
            AppLanguage::En => 0,
            AppLanguage::Ar => 1,
        },
        Ordering::Relaxed,
    );
}

#[inline]
pub fn active_language() -> AppLanguage {
    if ACTIVE_LANG.load(Ordering::Relaxed) == 1 {
        AppLanguage::Ar
    } else {
        AppLanguage::En
    }
}

#[inline]
pub fn is_rtl(lang: AppLanguage) -> bool {
    matches!(lang, AppLanguage::Ar)
}

#[inline]
pub fn mirror_x(container_x: f32, container_w: f32, elem_x: f32, elem_w: f32, rtl: bool) -> f32 {
    if rtl {
        container_x + container_w - (elem_x - container_x) - elem_w
    } else {
        elem_x
    }
}

fn tr_extra(en: &str) -> Option<&'static str> {
    Some(match en {
        // Settings Studio headers & buttons
        "Startup, Behavior & Quick Actions" => "بدء التشغيل والسلوك والإجراءات السريعة",
        "How Hover & Auto-Hide Work" => "كيف يعمل التمرير والإخفاء التلقائي",
        "Updates, Onboarding, Micro-Sounds & Backup" => "التحديثات والترحيب والأصوات والنسخ الاحتياطي",
        "Notch Shape Mode & Live Silhouette Preview" => "شكل النوتش والمعاينة المباشرة",
        "Target Display & Monitor Tracking" => "الشاشة المستهدفة وتتبع الشاشات",
        "Unified Expanded Notch Size (Consistent Across All Tabs)" => "الحجم الموحد للنوتش الموسع (ثابت في كل التبويبات)",
        "Global Scale, Offset & Typography" => "الحجم العام والإزاحة والخطوط",
        "Auto-Hide Timers & Thin-Line Intent Trigger" => "مؤقتات الإخفاء التلقائي وشريط التنشيط",
        "OLED Classic Solid Black Theme" => "سمة OLED الأسود الداكن الكلاسيكية",
        "Autonomous Cute Mascot Eyes" => "عيون التميمة الذكية",
        "Motion, Physics & Magnetic Edge Pull" => "الحركة والفيزياء والسحب المغناطيسي للحافة",
        "Dreamy Liquid-Blurred Album Background & Visual Polish" => "خلفية الألبوم الضبابية والتأثيرات البصرية",
        "Media Tab Background Customization · Live Preview" => "تخصيص خلفية تبويب الوسائط · معاينة حية",
        "Wave 3 Visual Craftsmanship & Interactions" => "جماليات والتفاعلات المتقدمة",
        "Modular Pages & Hover Icon Dock Order" => "ترتيب الصفحات وأيقونات الشريط السفلي",
        "Media Player & Audio Visualizer" => "مشغل الوسائط ومحلل الطيف الصوتي",
        "Track Change Toast & Lyrics Typography" => "إشعارات تغيير الأغنية وخطوط الكلمات",
        "Ambient Focus Sounds & Custom Loop Track" => "أصوات التركيز المحيطة والمقطع المخصص",
        "Gemini API Credentials (Windows DPAPI Protected)" => "مفتاح Gemini API (محمي بتشفير Windows DPAPI)",
        "Reliability, Web Grounding & Personas" => "الموثوقية والاحتياط التلقائي",
        "Reliability & Auto-Fallback" => "الموثوقية والاحتياط التلقائي",
        "Neural Read Aloud (Arabic & English Auto-Detected)" => "القراءة الصوتية العصبية (عربي وإنجليزي تلقائياً)",
        "Global Hotkeys & Instant Actions" => "اختصارات لوحة المفاتيح والإجراءات الفورية",
        "Screen Region OCR (High-DPI Preprocessing + AI Vision)" => "قراءة نصوص الشاشة (معالجة عالية الدقة + ذكاء اصطناعي)",
        "Egypt City Preset (Egyptian General Authority of Survey 19.5°/17.5°)" => "مدن مصر (الهيئة المصرية العامة للمساحة 19.5°/17.5°)",
        "Coordinates & Notifications" => "الإحداثيات والتنبيهات",
        "Smart Clipboard Intelligence, Quick Look & File Shelf" => "الحافظة الذكية والمعاينة السريعة ورف الملفات",
        "Smart Shelf Auto-Clean (Pin Protected)" => "التنظيف التلقائي الذكي للرف (محمي بالتثبيت)",
        "Screen & Video Recorder Studio Defaults" => "إعدادات مسجل الشاشة والفيديو الافتراضية",
        "Paired Android Companion (Wi-Fi + Tailscale Hybrid)" => "تطبيق الهاتف المقترن (Wi-Fi + Tailscale)",
        "One-Time Pairing QR Code (PC LAN + Tailscale + 256-Bit Token)" => "رمز الاقتران السريع QR (الشبكة المحلية + Tailscale)",
        "Received Files Destination, Tunnel, Encryption & Firewall" => "مجلد الاستلام والنفق والتشفير وجدار الحماية",
        "Continuity Clipboard, Battery Alerts & Phone Notifications" => "مزامنة الحافظة وتنبيهات البطارية وإشعارات الهاتف",
        "Virtual Camera Bridge (OBS / Zoom / Discord)" => "جسر الكاميرا الافتراضية (OBS / Zoom / Discord)",
        "Live HUD Capsule Preview & Instant Triggers" => "معاينة كبسولة التنبيهات المباشرة",
        "Daily Glance Welcome Pill" => "كبسولة الترحيب اليومية",
        "Smart HUD Popups, Live Activities & Process Monitor" => "التنبيهات الذكية والأنشطة الحية ومراقب الأداء",
        "Settings Backup & Restore (.json)" => "نسخ احتياطي واستعادة الإعدادات (.json)",
        "Diagnostic Log, Archive & Issue Reporting" => "سجل التشخيص والأرشيف والإبلاغ عن المشاكل",
        "Launch Nens at Windows Login" => "تشغيل Nens تلقائياً عند دخول ويندوز",
        "Remember Last Active Tab (Off = Start at Music)" => "تذكر آخر تبويب مفتوح (معطل = البدء بالوسائط)",
        "Daily Glance Welcome Pill (First Launch of Day)" => "كبسولة النظرة اليومية عند أول تشغيل باليوم",
        "Refresh" => "تحديث",
        // Notch UI tabs, buttons & empty states
        "Nothing Playing" => "لا يوجد تشغيل حالياً",
        "No media" => "لا توجد وسائط",
        "Files" => "ملفات",
        "Clipboard" => "الحافظة",
        "Phone" => "الهاتف",
        "Files Tray" => "رف الملفات",
        "Drop files onto Nens for Files Tray or instant Phone beam." => "أسقط الملفات هنا للرف أو لإرسالها فوراً للهاتف.",
        "Clipboard history is empty — copied text, links, or screenshots appear here." => "سجل الحافظة فارغ — النصوص والروابط ولقطات الشاشة المنسوخة ستظهر هنا.",
        "Clear Clipboard History" => "مسح سجل الحافظة",
        "Chat" => "دردشة",
        "Live" => "مباشر",
        "Ambience" => "الأجواء",
        "Pomodoro" => "بومودورو",
        "Timer" => "المؤقت",
        "Sounds" => "الأصوات",
        "Stopwatch" => "ساعة إيقاف",
        "Choose Folder..." => "اختر مجلداً...",
        "BREAK" => "استراحة",
        "STOPWATCH" => "ساعة الإيقاف",
        "Reset" => "إعادة ضبط",
        "Record Screen" => "تسجيل الشاشة",
        "Record Region" => "تسجيل منطقة",
        "Record Window" => "تسجيل نافذة",
        "Pause" => "إيقاف مؤقت",
        "Resume" => "استئناف",
        "Stop" => "إيقاف",
        "Phone Wireless Camera" => "كاميرا الهاتف اللاسلكية",
        "Close Camera" => "إغلاق الكاميرا",
        "Laptop" => "الحاسوب",
        "Done" => "تم",
        "Clear" => "مسح",
        "Save As..." => "حفظ باسم...",
        "Skip" => "تخطي",
        "Next >" => "التالي >",
        "Next →" => "التالي ←",
        "Finish ✓" => "إنهاء ✓",
        "Active" => "نشط",
        // Exact SettingsSection::title() labels (8 categories) + Search Studio strings
        "Appearance" => "المظهر",
        "Motion & Feel" => "الحركة والإحساس",
        "Media & HUD" => "الوسائط والمؤشرات",
        "Widgets & Calendar" => "الأدوات والتقويم",
        "Productivity" => "الإنتاجية",
        "AI, Phone & Mascot" => "الذكاء والهاتف والتميمة",
        "Shortcuts & Diagnostics" => "الاختصارات والتشخيص",
        "Search Results" => "نتائج البحث",
        "Clear Search" => "مسح البحث",
        "Reset Section" => "إعادة ضبط القسم",
        "Reset to Preset" => "إعادة للوضع الافتراضي",
        "Advanced" => "متقدم",
        "Open Logs Folder" => "فتح مجلد السجلات",
        "Open Config Folder" => "فتح مجلد الإعدادات",
        "Pages" => "الصفحات",
        "Music & Lyrics" => "الموسيقى والكلمات",
        "Prayer Times" => "مواقيت الصلاة",
        "Recorder" => "المسجل",
        "HUD & Popups" => "المؤشرات والمنبثقات",
        "Notch Shape" => "شكل النوتش",
        "Classic" => "كلاسيكي",
        "Floating" => "عائم",
        "Attached to top screen bezel" => "متصل بالحافة العلوية للشاشة",
        "Detached island w/ soft shadow" => "كبسولة عائمة بظل ناعم",
        "Target Display & Monitor Arrangement" => "الشاشة المستهدفة وترتيب الشاشات",
        "IN YOUR NOTCH · Drag to Reorder" => "في النوتش · اسحب لإعادة الترتيب",
        "HIDDEN" => "مخفي",
        "Privacy Indicator Dots (Green Camera / Orange Mic)" => "نقاط مؤشر الخصوصية (كاميرا خضراء / ميكروفون برتقالي)",
        "Subtle Fluid UI Micro-Sounds (Expand, Tab Switch, Phone Sync)" => "أصوات واجهة سلسة لطيفة (توسيع، تبديل التبويبات، مزامنة الهاتف)",
        _ => return None,
    })
}

/// Translates static English UI strings into idiomatic Arabic when `AppLanguage::Ar` is active.
pub fn tr(lang: AppLanguage, en: &str) -> &str {
    if matches!(lang, AppLanguage::En) {
        return en;
    }
    if let Some(hit) = tr_extra(en) {
        return hit;
    }
    match en {
        // Navigation Tabs & Shell
        "Media" => "الوسائط",
        "Shelf" => "الرف",
        "Ask AI" => "اسأل الذكاء",
        "Focus" => "التركيز",
        "Prayer" => "الصلاة",
        "Record" => "التسجيل",
        "Mirror" => "المرآة",
        "Widgets" => "الأدوات",
        "Settings" => "الإعدادات",
        "Control Studio" => "استوديو التحكم",
        "Search settings..." => "ابحث في الإعدادات...",
        "No matching settings" => "لا توجد إعدادات مطابقة",
        "Save & Apply" => "حفظ وتطبيق",
        "Close" => "إغلاق",
        "Back" => "رجوع",
        "Skip" => "تخطي",
        "Next" => "التالي",
        "Finish" => "إنهاء",

        // Settings Sidebar Sections
        "General" => "عام",
        "Display & Auto-Hide" => "العرض والإخفاء التلقائي",
        "Appearance & Motion" => "المظهر والحركة",
        "Tabs & Dock Order" => "التبويبات وترتيب الشريط",
        "Music, Lyrics & Focus" => "الموسيقى والكلمات والتركيز",
        "AI Assistant & Keys" => "المساعد الذكي والمفاتيح",
        "Prayer & Times" => "الصلاة والمواقيت",
        "Shelf & Clipboard" => "الرف والحافظة",
        "Phone Drop" => "ربط الهاتف",
        "HUD & Telemetry" => "المؤشرات والقياس",
        "Diagnostics" => "التشخيص",
        "Test Lab" => "مختبر الاختبار",

        // Language & Settings General
        "Language / اللغة" => "اللغة / Language",
        "Interface Language" => "لغة الواجهة",
        "Startup, Behavior & Quick Actions" => "بدء التشغيل والسلوك والاختصارات",
        "Launch Nens at Windows Login" => "تشغيل Nens عند تسجيل الدخول",
        "Remember Last Active Tab (Off = Always Open Media Tab)" => "تذكّر آخر تبويب مفتوح (إيقاف = تبويب الوسائط)",
        "Daily Glance Welcome Pill (First Unlock / Launch of Day)" => "كبسولة النظرة اليومية عند أول فتح",
        "Preview Daily Glance Pill (Hijri + Date + Next Prayer)" => "معاينة النظرة اليومية (هجري + تاريخ + الصلاة)",
        "Preview" => "معاينة",
        "How Hover & Auto-Hide Work" => "كيف يعمل التمرير والإخفاء التلقائي",
        "Updates, Onboarding, Micro-Sounds & Backup" => "التحديثات والجولة التعريفية والأصوات والنسخ الاحتياطي",
        "Check GitHub Releases Now" => "التحقق من التحديثات الآن",
        "Check Updates" => "تحقق",
        "Replay Intro" => "إعادة الجولة",
        "Export Backup" => "تصدير نسخة",
        "Import Backup" => "استيراد نسخة",
        "Settings updated" => "تم تحديث الإعدادات",

        // Music Tab
        "Nothing Playing" => "لا يوجد تشغيل حالياً",
        "Start audio in any app to see album artwork, ambient glow & synced lyrics." => "شغّل الصوت في أي تطبيق لعرض الغلاف والتوهج والكلمات المتزامنة.",
        "No Active Track" => "لا يوجد مقطع نشط",
        "Synced Lyrics" => "الكلمات المتزامنة",
        "App Volumes" => "مستويات صوت التطبيقات",
        "Audio Output" => "مخرج الصوت",

        // Shelf & Clipboard & Transform Studio
        "Files" => "الملفات",
        "Clipboard" => "الحافظة",
        "Phone" => "الهاتف",
        "All" => "الكل",
        "Images" => "الصور",
        "PDFs" => "ملفات PDF",
        "Audio" => "الصوت",
        "Pinned" => "المثبتة",
        "Drop files here" => "أفلت الملفات هنا",
        "Drop onto Shelf or onto Ask AI" => "أفلت على الرف أو على اسأل الذكاء",
        "Transform Studio" => "استوديو التحويل",
        "Run Transform" => "تنفيذ التحويل",
        "Apply" => "تطبيق",

        // Ask AI
        "Chat" => "محادثة",
        "Live" => "مباشر",
        "New Chat" => "محادثة جديدة",
        "Ask Gemini anything..." => "اسأل Gemini أي شيء...",
        "Thinking..." => "يفكر...",
        "Web Search" => "بحث الويب",

        // Focus & Record & Mirror
        "Deep Focus" => "تركيز عميق",
        "Pomodoro" => "بومودورو",
        "Break" => "استراحة",
        "Start" => "بدء",
        "Pause" => "إيقاف مؤقت",
        "Resume" => "استئناف",
        "Reset" => "إعادة ضبط",
        "Stop" => "إيقاف",
        "Webcam Mirror" => "مرآة الكاميرا",
        "Phone Wireless Camera" => "كاميرا الهاتف اللاسلكية",
        "PC Cam" => "كاميرا الحاسوب",
        "Close Camera" => "إغلاق الكاميرا",

        // Onboarding
        "1 · Choose Your Notch Shape" => "١ · اختر شكل النوتش",
        "2 · Optional Gemini AI Key" => "٢ · مفتاح Gemini الاختياري",
        "3 · Pair Android Companion" => "٣ · ربط تطبيق الهاتف",
        "Hardware Notch" => "نوتش علوي مدمج",
        "Dynamic Island" => "جزيرة ديناميكية",
        "Top-edge seamless cutout" => "قصّة علوية مندمجة بالحافة",
        "Floating rounded capsule" => "كبسولة عائمة مستديرة",

        // Notifications, Diagnostics & Update Pill
        "Notifications" => "الإشعارات",
        "Export Diagnostics ZIP" => "تصدير حزمة التشخيص",
        "Report Issue" => "الإبلاغ عن مشكلة",
        "Reply" => "رد",
        "Send" => "إرسال",
        "Type quick reply... (Enter)" => "اكتب رداً سريعاً... (Enter)",
        "Update Available" => "يتوفر تحديث جديد",
        "Downloading..." => "جارٍ التنزيل...",
        "Installing update..." => "جارٍ تثبيت التحديث...",

        _ => en,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn i18n_arabic_translations_and_rtl_mirror_work() {
        assert!(!is_rtl(AppLanguage::En));
        assert!(is_rtl(AppLanguage::Ar));
        assert_eq!(tr(AppLanguage::En, "Settings"), "Settings");
        assert_eq!(tr(AppLanguage::Ar, "Settings"), "الإعدادات");
        assert_eq!(tr(AppLanguage::Ar, "Media"), "الوسائط");
        assert_eq!(tr(AppLanguage::Ar, "Save & Apply"), "حفظ وتطبيق");

        // Mirror an element at x=20, w=80 inside [0..400] -> should land at 400 - 20 - 80 = 300
        let mx = mirror_x(0.0, 400.0, 20.0, 80.0, true);
        assert!((mx - 300.0).abs() < 0.01);
        assert!((mirror_x(0.0, 400.0, 20.0, 80.0, false) - 20.0).abs() < 0.01);
    }
}
