//! M11-F01: grab one picture of the primary monitor with the same library the app's recorder uses
//! (windows-capture 2.0.1): `grab wgc out.png` (Windows Graphics Capture) or `grab dxgi out.png`
//! (DXGI Desktop Duplication). Throw-away.
use windows_capture::capture::{Context, GraphicsCaptureApiHandler};
use windows_capture::dxgi_duplication_api::DxgiDuplicationApi;
use windows_capture::encoder::ImageFormat;
use windows_capture::frame::Frame;
use windows_capture::graphics_capture_api::InternalCaptureControl;
use windows_capture::monitor::Monitor;
use windows_capture::settings::{ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings, MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings};

struct Cap { n: u32, out: String }
impl GraphicsCaptureApiHandler for Cap {
    type Flags = String;
    type Error = Box<dyn std::error::Error + Send + Sync>;
    fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> { Ok(Self { n: 0, out: ctx.flags }) }
    fn on_frame_arrived(&mut self, frame: &mut Frame, control: InternalCaptureControl) -> Result<(), Self::Error> {
        self.n += 1;
        if self.n >= 6 {
            frame.save_as_image(&self.out, ImageFormat::Png)?;
            println!("wgc frame {}x{} saved", frame.width(), frame.height());
            control.stop();
        }
        Ok(())
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let out = a[2].clone();
    match a[1].as_str() {
        "wgc" => {
            let s = Settings::new(Monitor::primary().unwrap(), CursorCaptureSettings::WithoutCursor, DrawBorderSettings::WithoutBorder,
                SecondaryWindowSettings::Default, MinimumUpdateIntervalSettings::Default, DirtyRegionSettings::Default, ColorFormat::Bgra8, out);
            println!("{:?}", Cap::start(s).err().map(|e| e.to_string()));
        }
        _ => {
            let mut d = DxgiDuplicationApi::new(Monitor::primary().unwrap()).expect("dxgi");
            for i in 0..30 {
                match d.acquire_next_frame(200) {
                    Ok(mut f) => { if i >= 3 { f.save_as_image(&out, ImageFormat::Png).expect("save"); println!("dxgi frame saved"); return; } }
                    Err(e) => println!("dxgi err {e}"),
                }
            }
        }
    }
}
