use super::*;

#[inline]
pub(in crate::render::ui) fn push_hit(
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    action: UiAction,
) {
    let control_id = action_control_id(&action);
    app.hit_targets.push(HitTarget {
        x: cx + (x - cx) * sc,
        y: y * sc + app.notch_top_y_dip,
        w: w * sc,
        h: h * sc,
        action,
        dblclick_action: None,
        control_id,
        shelf_drag_index: None,
        phone_photo_drag_id: None,
        volume_drag: false,
        seek_drag: false,
        preview_seek_drag: false,
        preview_vol_drag: false,
        focus_vol_drag: false,
        focus_mix_vol_sound: None,
        app_vol_pid: None,
        voice_scrub_id: None,
        swipe_dismiss_id: None,
    });
}

#[inline]
pub(in crate::render::ui) fn push_hit_dblclick(
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    action: UiAction,
    dblclick_action: UiAction,
) {
    let control_id = action_control_id(&action);
    app.hit_targets.push(HitTarget {
        x: cx + (x - cx) * sc,
        y: y * sc + app.notch_top_y_dip,
        w: w * sc,
        h: h * sc,
        action,
        dblclick_action: Some(dblclick_action),
        control_id,
        shelf_drag_index: None,
        phone_photo_drag_id: None,
        volume_drag: false,
        seek_drag: false,
        preview_seek_drag: false,
        preview_vol_drag: false,
        focus_vol_drag: false,
        focus_mix_vol_sound: None,
        app_vol_pid: None,
        voice_scrub_id: None,
        swipe_dismiss_id: None,
    });
}

#[inline]
pub(in crate::render::ui) fn push_hit_special(
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    action: UiAction,
    shelf_drag_index: Option<usize>,
    volume_drag: bool,
    seek_drag: bool,
) {
    let control_id = action_control_id(&action);
    app.hit_targets.push(HitTarget {
        x: cx + (x - cx) * sc,
        y: y * sc + app.notch_top_y_dip,
        w: w * sc,
        h: h * sc,
        action,
        dblclick_action: None,
        control_id,
        shelf_drag_index,
        phone_photo_drag_id: None,
        volume_drag,
        seek_drag,
        preview_seek_drag: false,
        preview_vol_drag: false,
        focus_vol_drag: false,
        focus_mix_vol_sound: None,
        app_vol_pid: None,
        voice_scrub_id: None,
        swipe_dismiss_id: None,
    });
}

#[inline]
pub(in crate::render::ui) fn push_hit_special_dblclick(
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    action: UiAction,
    dblclick_action: UiAction,
    shelf_drag_index: Option<usize>,
) {
    let control_id = action_control_id(&action);
    app.hit_targets.push(HitTarget {
        x: cx + (x - cx) * sc,
        y: y * sc + app.notch_top_y_dip,
        w: w * sc,
        h: h * sc,
        action,
        dblclick_action: Some(dblclick_action),
        control_id,
        shelf_drag_index,
        phone_photo_drag_id: None,
        volume_drag: false,
        seek_drag: false,
        preview_seek_drag: false,
        preview_vol_drag: false,
        focus_vol_drag: false,
        focus_mix_vol_sound: None,
        app_vol_pid: None,
        voice_scrub_id: None,
        swipe_dismiss_id: None,
    });
}

#[inline]
pub(in crate::render::ui) fn push_hit_phone_photo_drag(
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    action: UiAction,
    dblclick_action: UiAction,
    photo_id: u64,
) {
    let control_id = action_control_id(&action);
    app.hit_targets.push(HitTarget {
        x: cx + (x - cx) * sc,
        y: y * sc + app.notch_top_y_dip,
        w: w * sc,
        h: h * sc,
        action,
        dblclick_action: Some(dblclick_action),
        control_id,
        shelf_drag_index: None,
        phone_photo_drag_id: Some(photo_id),
        volume_drag: false,
        seek_drag: false,
        preview_seek_drag: false,
        preview_vol_drag: false,
        focus_vol_drag: false,
        focus_mix_vol_sound: None,
        app_vol_pid: None,
        voice_scrub_id: None,
        swipe_dismiss_id: None,
    });
}

#[inline]
pub(in crate::render::ui) fn push_hit_preview_drag(
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    action: UiAction,
    is_seek: bool,
) {
    let control_id = action_control_id(&action);
    app.hit_targets.push(HitTarget {
        x: cx + (x - cx) * sc,
        y: y * sc + app.notch_top_y_dip,
        w: w * sc,
        h: h * sc,
        action,
        dblclick_action: None,
        control_id,
        shelf_drag_index: None,
        phone_photo_drag_id: None,
        volume_drag: false,
        seek_drag: false,
        preview_seek_drag: is_seek,
        preview_vol_drag: !is_seek,
        focus_vol_drag: false,
        focus_mix_vol_sound: None,
        app_vol_pid: None,
        voice_scrub_id: None,
        swipe_dismiss_id: None,
    });
}

#[inline]
pub(in crate::render::ui) fn push_hit_focus_vol(
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    action: UiAction,
) {
    let control_id = action_control_id(&action);
    app.hit_targets.push(HitTarget {
        x: cx + (x - cx) * sc,
        y: y * sc + app.notch_top_y_dip,
        w: w * sc,
        h: h * sc,
        action,
        dblclick_action: None,
        control_id,
        shelf_drag_index: None,
        phone_photo_drag_id: None,
        volume_drag: false,
        seek_drag: false,
        preview_seek_drag: false,
        preview_vol_drag: false,
        focus_vol_drag: true,
        focus_mix_vol_sound: None,
        app_vol_pid: None,
        voice_scrub_id: None,
        swipe_dismiss_id: None,
    });
}

#[inline]
pub(in crate::render::ui) fn push_hit_focus_mix_vol(
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    sound: FocusSoundKind,
) {
    let action = UiAction::ToggleFocusSoundMix(sound);
    let control_id = 2970 + (sound.index() as u32);
    app.hit_targets.push(HitTarget {
        x: cx + (x - cx) * sc,
        y: y * sc + app.notch_top_y_dip,
        w: w * sc,
        h: h * sc,
        action,
        dblclick_action: None,
        control_id,
        shelf_drag_index: None,
        phone_photo_drag_id: None,
        volume_drag: false,
        seek_drag: false,
        preview_seek_drag: false,
        preview_vol_drag: false,
        focus_vol_drag: false,
        focus_mix_vol_sound: Some(sound),
        app_vol_pid: None,
        voice_scrub_id: None,
        swipe_dismiss_id: None,
    });
}

#[inline]
pub(in crate::render::ui) fn push_hit_app_vol(
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    pid: u32,
) {
    let action = UiAction::RefreshAppVolumes;
    let control_id = 3000 + (pid % 200);
    app.hit_targets.push(HitTarget {
        x: cx + (x - cx) * sc,
        y: y * sc + app.notch_top_y_dip,
        w: w * sc,
        h: h * sc,
        action,
        dblclick_action: None,
        control_id,
        shelf_drag_index: None,
        phone_photo_drag_id: None,
        volume_drag: false,
        seek_drag: false,
        preview_seek_drag: false,
        preview_vol_drag: false,
        focus_vol_drag: false,
        focus_mix_vol_sound: None,
        app_vol_pid: Some(pid),
        voice_scrub_id: None,
        swipe_dismiss_id: None,
    });
}

#[inline]
pub(in crate::render::ui) fn push_hit_voice_scrub(
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    notif_id: u64,
) {
    let action = UiAction::NotifInboxScrubVoice(notif_id, 0.0);
    let control_id = action_control_id(&action);
    app.hit_targets.push(HitTarget {
        x: cx + (x - cx) * sc,
        y: y * sc + app.notch_top_y_dip,
        w: w * sc,
        h: h * sc,
        action,
        dblclick_action: None,
        control_id,
        shelf_drag_index: None,
        phone_photo_drag_id: None,
        volume_drag: false,
        seek_drag: false,
        preview_seek_drag: false,
        preview_vol_drag: false,
        focus_vol_drag: false,
        focus_mix_vol_sound: None,
        app_vol_pid: None,
        voice_scrub_id: Some(notif_id),
        swipe_dismiss_id: None,
    });
}

#[inline]
pub(in crate::render::ui) fn push_hit_swipe_card(
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    card_id: u64,
    is_shelf: bool,
    action: UiAction,
) {
    let control_id = action_control_id(&action);
    app.hit_targets.push(HitTarget {
        x: cx + (x - cx) * sc,
        y: y * sc + app.notch_top_y_dip,
        w: w * sc,
        h: h * sc,
        action,
        dblclick_action: None,
        control_id,
        shelf_drag_index: None,
        phone_photo_drag_id: None,
        volume_drag: false,
        seek_drag: false,
        preview_seek_drag: false,
        preview_vol_drag: false,
        focus_vol_drag: false,
        focus_mix_vol_sound: None,
        app_vol_pid: None,
        voice_scrub_id: None,
        swipe_dismiss_id: Some((card_id, is_shelf)),
    });
}

