use std::process::Command;

/// 触发跨平台原生系统通知（macOS Notification Center / Windows PowerShell Toast）。
/// 当环境变量 `FOLIO_DISABLE_OS_NOTIFY=1` 时静默跳过（供自动化单元/E2E 测试使用）。
pub fn send_desktop_notification(title: &str, body: &str) {
    if std::env::var("FOLIO_DISABLE_OS_NOTIFY").ok().as_deref() == Some("1") {
        return;
    }

    let clean_title = title.replace(['"', '\\', '\n'], " ");
    let clean_body = body.replace(['"', '\\', '\n'], " ");

    #[cfg(target_os = "macos")]
    {
        let script = format!(
            "display notification \"{clean_body}\" with title \"{clean_title}\""
        );
        let _ = Command::new("osascript").arg("-e").arg(script).spawn();
    }

    #[cfg(target_os = "windows")]
    {
        let ps = format!(
            "[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] > $null; \
             $xml = [Windows.UI.Notifications.ToastNotificationManager]::GetTemplateContent([Windows.UI.Notifications.ToastTemplateType]::ToastText02); \
             $txt = $xml.GetElementsByTagName('text'); \
             $txt.Item(0).AppendChild($xml.CreateTextNode('{clean_title}')) > $null; \
             $txt.Item(1).AppendChild($xml.CreateTextNode('{clean_body}')) > $null; \
             $toast = [Windows.UI.Notifications.ToastNotification]::new($xml); \
             [Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('Folio Desktop').Show($toast);"
        );
        let _ = Command::new("powershell")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
            .spawn();
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = Command::new("notify-send")
            .args([&clean_title, &clean_body])
            .spawn();
    }
}
