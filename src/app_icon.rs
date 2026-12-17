use gtk::{gdk, gdk_pixbuf, gio};

const SVG_RESOURCE: &str = "/dev/streamdeck/EventMonitor/icons/scalable/apps/sdeck-plus.svg";
const QUIT_RESOURCE: &str = "/dev/streamdeck/EventMonitor/icons/scalable/actions/sdeck-quit.svg";
/// Size of the tray menu's Quit picture.
pub const QUIT_MENU_PX: i32 = 16;

/// Registers the bundled icon resources once per process.
fn ensure_resources() -> Result<(), Box<dyn std::error::Error>> {
    static REGISTERED: std::sync::OnceLock<Result<(), String>> = std::sync::OnceLock::new();
    REGISTERED
        .get_or_init(|| {
            gio::resources_register_include!("icons.gresource").map_err(|error| error.to_string())
        })
        .clone()
        .map_err(Into::into)
}

/// The tray menu's Quit picture as PNG bytes. Tray hosts resolve menu icon
/// names with their own icon theme, where `application-exit` may be missing,
/// so Quit carries its own picture instead.
pub fn quit_menu_png() -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    ensure_resources()?;
    let pixbuf = gdk_pixbuf::Pixbuf::from_resource_at_scale(
        QUIT_RESOURCE,
        QUIT_MENU_PX,
        QUIT_MENU_PX,
        true,
    )?;
    Ok(pixbuf.save_to_bufferv("png", &[])?)
}

pub fn register() -> Result<(), Box<dyn std::error::Error>> {
    ensure_resources()?;
    let display = gdk::Display::default()
        .ok_or_else(|| std::io::Error::other("GTK display is unavailable"))?;
    gtk::IconTheme::for_display(&display).add_resource_path("/dev/streamdeck/EventMonitor/icons");
    gtk::Window::set_default_icon_name(crate::APP_NAME);
    Ok(())
}

pub fn tray_pixmap() -> Result<ksni::Icon, Box<dyn std::error::Error>> {
    let pixbuf = gdk_pixbuf::Pixbuf::from_resource_at_scale(SVG_RESOURCE, 64, 64, true)?
        .add_alpha(false, 0, 0, 0)?;
    let pixels = pixbuf.read_pixel_bytes();
    Ok(ksni::Icon {
        width: pixbuf.width(),
        height: pixbuf.height(),
        data: argb_pixels(
            pixels.as_ref(),
            usize::try_from(pixbuf.width())?,
            usize::try_from(pixbuf.rowstride())?,
        ),
    })
}

fn argb_pixels(pixels: &[u8], width: usize, rowstride: usize) -> Vec<u8> {
    pixels
        .chunks(rowstride)
        .flat_map(|row| {
            row.as_chunks::<4>()
                .0
                .iter()
                .take(width)
                .flat_map(|rgba| [rgba[3], rgba[0], rgba[1], rgba[2]])
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_pixels_keep_alpha_and_colors_without_row_padding() {
        let rgba = [255, 0, 0, 128, 42, 42, 42, 42, 0, 0, 255, 255];
        let argb = argb_pixels(&rgba, 1, 8);
        assert_eq!(argb, [128, 255, 0, 0, 255, 0, 0, 255]);
    }

    #[test]
    fn the_quit_menu_picture_is_a_png_of_the_menu_size_with_visible_pixels() {
        let png = quit_menu_png().expect("the bundled quit picture renders");
        let pixbuf = gdk_pixbuf::Pixbuf::from_read(std::io::Cursor::new(png.clone()))
            .expect("the quit picture is a readable PNG");
        assert_eq!(&png[..4], &[0x89, b'P', b'N', b'G']);
        assert_eq!(
            (pixbuf.width(), pixbuf.height()),
            (QUIT_MENU_PX, QUIT_MENU_PX)
        );
        assert!(pixbuf.has_alpha());
        let pixels = pixbuf.read_pixel_bytes();
        assert!(
            pixels.as_ref().chunks(4).any(|rgba| rgba[3] > 0),
            "the picture is not empty"
        );
    }
}
