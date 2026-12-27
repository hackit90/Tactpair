//! Version discovery only. Installation stays in the vendor's own updater.
use super::*;
use crate::firmware;

fn mouse_version(baseline: Option<&(u64, String)>, current: Option<(u64, &str)>) -> String {
    match (baseline, current) {
        (_, None) => "Wake the mouse or connect its USB cable, then read again.".into(),
        (Some((old_id, old)), Some((id, _))) if *old_id != id => {
            format!("First reading {old} · USB connection changed. Confirm the device in CORE.")
        }
        (Some((_, old)), Some((_, now))) if old != now => {
            format!("Version changed from {old} to {now} on this connection.")
        }
        _ => "Copy the version, then quit Tactpair. Reopen after updating to compare.".into(),
    }
}

impl Studio {
    fn vendor_link(
        &self,
        id: &'static str,
        label: &'static str,
        url: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        Button::new(id)
            .label(label)
            .icon(IconName::ExternalLink)
            .tooltip(url)
            .on_click(cx.listener(move |this, _, _, cx| {
                if native::open_url(url).is_err() {
                    this.error = Some(
                        "Could not open the manufacturer’s website. Check your default browser."
                            .into(),
                    );
                    cx.notify();
                }
            }))
            .into_any_element()
    }

    pub(super) fn firmware_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let s = &self.snapshot;
        let locked = self.busy || self.service_failed || !self.loaded;
        let simulated = s.preview && !s.device_preview;
        let current = s
            .mouse_endpoint()
            .zip(s.mouse.as_ref())
            .filter(|_| s.mouse_writable())
            .map(|(id, m)| (id, m.firmware.as_str()));
        let kb = s.keyboard_release.as_deref().unwrap_or("Not checked");
        let measured = current.map_or("Not read", |(_, now)| now);
        let guide = mouse_version(self.firmware_baseline.as_ref(), current);
        let version = measured.to_owned();
        let card = |icon, name: &'static str, connected| {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .px_5()
                .py_3()
                .rounded(px(14.))
                .bg(rgb(SURFACE))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(Icon::new(icon).size_5().text_color(rgb(ACCENT)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_lg()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(name),
                        )
                        .child(connection(if simulated { "Sample" } else { "" }, connected)),
                )
        };
        div().flex().flex_col().gap_4()
            .child(title("Firmware updates","Install with the manufacturer’s tool. Keep the device connected until it finishes."))
            .child(card(IconName::Keyboard,"Endgame Gear KB65HE",s.keyboard_connected())
                .child(div().flex().gap_4().child(metric(if simulated {"Sample release"} else {"Vendor release"},kb))
                    .child(metric("Installed version","Check in the Windows tool")))
                .child(div().text_sm().text_color(rgb(MUTED)).child(if simulated {"Demo data for the original KB65HE. A live check contacts GitHub."}else{"Checks GitHub for the original KB65HE. The 8K edition uses a different tool."}))
                .child(div().flex().gap_2().child(Button::new("check-kb-release").primary().icon(IconName::RefreshCw)
                   .label(if simulated{"Check sample"}else{"Check release"}).disabled(locked)
                   .on_click(cx.listener(|this,_,_,cx|this.send(Command::CheckKeyboardFirmware,"Checking the KB65HE release",cx))))
                   .child(self.vendor_link("endgame-tool","Windows downloads",firmware::KEYBOARD_URL,cx))))
            .child(card(IconName::Mouse,"Glorious Model D- Wireless",s.mouse_connected())
                .child(div().flex().gap_4().child(metric(if simulated{"Sample firmware"}else{"Installed firmware"},measured))
                    .child(metric("Available version","Check in Glorious CORE")))
                .child(div().text_sm().text_color(rgb(MUTED)).child(guide))
                .child(div().flex().gap_2()
                    .child(Button::new("recheck-fw").icon(IconName::RefreshCw).label(if simulated{"Read sample"}else{"Read mouse again"}).disabled(locked)
                         .on_click(cx.listener(|this,_,_,cx|this.send(Command::Refresh,"Reading mouse firmware",cx))))
                    .child(Button::new("copy-fw").label("Copy version").icon(IconName::Copy)
                        .disabled(locked || current.is_none())
                        .on_click(cx.listener(move |this,_,_,cx|{
                            cx.write_to_clipboard(ClipboardItem::new_string(version.clone()));
                            this.status="Mouse firmware version copied".into();cx.notify();
                        })))
                    .child(self.vendor_link("glorious-tool","Get Glorious CORE",firmware::MOUSE_URL,cx))))
            .child(div().text_color(rgb(MUTED)).text_sm().child("Glorious lists CORE for macOS Big Sur to Sonoma on Apple silicon. Check compatibility before installing."))
            .into_any_element()
    }
}
#[cfg(test)]
mod tests {
    use super::mouse_version;
    #[test]
    fn version_comparison_does_not_certify_a_different_device() {
        let old = (10, "1.2".into());
        assert!(mouse_version(Some(&old), None).contains("Wake"));
        assert!(mouse_version(Some(&old), Some((10, "1.3"))).contains("1.2 to 1.3"));
        assert!(mouse_version(Some(&old), Some((15, "1.3"))).contains("connection changed"));
        assert!(!mouse_version(Some(&old), Some((10, "1.2"))).contains("changed"));
    }
}
