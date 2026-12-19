//! Lecture des vidéos (MP4, MOV, AVI, MKV, WebM, WMV…) par les bibliothèques FFmpeg.
//!
//! FFmpeg n'est pas dans le programme : à la première vidéo ouverte, et avec l'accord de
//! la personne (comme le modèle de détourage), l'archive FFmpeg 8.1 (bibliothèques LGPL
//! de BtbN FFmpeg-Builds, copie publiée dans une release de rusty_photo) est téléchargée,
//! son empreinte SHA-256 vérifiée, puis **seules les bibliothèques** (DLL ou .so) sont
//! extraites dans le dossier de données. Les programmes `ffmpeg`/`ffplay` de l'archive ne
//! sont jamais extraits ni lancés : rusty_photo charge les bibliothèques lui-même.
//!
//! Les structures C lues ici (`AVFormatContext`, `AVStream`, `AVPacket`, `AVFrame`)
//! reprennent exactement l'ordre des champs des en-têtes de FFmpeg 8.1, jusqu'au dernier
//! champ utilisé : la version téléchargée est fixée (empreinte vérifiée), la disposition
//! en mémoire l'est donc aussi.

use super::{Clip, Frame, DEFAULT_DELAY_MS};
use libloading::{Library, Symbol};
use std::ffi::{c_char, c_int, c_uint, c_void, CStr, CString};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

/// Archive FFmpeg pour cette plateforme.
pub struct Package {
    pub file: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub size: u64,
}

/// Version de FFmpeg (dossier des bibliothèques extraites).
pub const VERSION: &str = "8.1";

#[cfg(windows)]
pub const PACKAGE: Package = Package {
    file: "ffmpeg-n8.1.4-43-gfc652537fd-win64-lgpl-shared-8.1.zip",
    url: "https://github.com/rusty-suite/rusty_photo/releases/download/ffmpeg-8.1/ffmpeg-n8.1.4-43-gfc652537fd-win64-lgpl-shared-8.1.zip",
    sha256: "275ecd881e628915b1f3d523d2bff857139cd63de43ff7c1d97b43ea62732f50",
    size: 81_419_728,
};

#[cfg(not(windows))]
pub const PACKAGE: Package = Package {
    file: "ffmpeg-n8.1.4-43-gfc652537fd-linux64-lgpl-shared-8.1.tar.xz",
    url: "https://github.com/rusty-suite/rusty_photo/releases/download/ffmpeg-8.1/ffmpeg-n8.1.4-43-gfc652537fd-linux64-lgpl-shared-8.1.tar.xz",
    sha256: "e45b49bc0de1d51266438be1241c6de8950e408acabcdcdd801910638d3a93b6",
    size: 48_777_080,
};

/// Bibliothèques chargées, dans l'ordre des dépendances (chacune ne dépend que des
/// précédentes) : nom du fichier extrait.
#[cfg(windows)]
const LIBS: [&str; 5] = ["avutil-60.dll", "swresample-6.dll", "swscale-9.dll", "avcodec-62.dll", "avformat-62.dll"];
#[cfg(not(windows))]
const LIBS: [&str; 5] = ["libavutil.so.60", "libswresample.so.6", "libswscale.so.9", "libavcodec.so.62", "libavformat.so.62"];

/// Extensions de vidéo proposées à l'ouverture.
pub const EXTENSIONS: &[&str] = &["mp4", "m4v", "mov", "avi", "mkv", "webm", "wmv", "mpg", "mpeg", "ts", "mts", "m2ts", "3gp", "flv", "ogv"];

/// Images décodées au plus (mémoire) ; au-delà, la fin de la vidéo est ignorée.
pub const MAX_FRAMES: usize = 1800;

pub fn dir(work_dir: &Path) -> PathBuf {
    work_dir.join(format!("ffmpeg-{VERSION}"))
}

pub fn installed(work_dir: &Path) -> bool {
    LIBS.iter().all(|l| dir(work_dir).join(l).is_file())
}

/// Télécharge l'archive (progression en octets dans `progress`), vérifie son empreinte et
/// extrait les bibliothèques et la licence.
pub fn install(work_dir: &Path, progress: Arc<AtomicU64>) -> Result<(), String> {
    let resp = ureq::get(PACKAGE.url).call().map_err(|e| e.to_string())?;
    let mut reader = resp.into_reader().take(PACKAGE.size + 1024);
    let mut bytes = Vec::with_capacity(PACKAGE.size as usize);
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&buf[..n]);
        progress.store(bytes.len() as u64, Ordering::Relaxed);
    }
    let digest: String = {
        use sha2::Digest;
        sha2::Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect()
    };
    if digest != PACKAGE.sha256 {
        return Err("empreinte de l'archive FFmpeg incorrecte".into());
    }
    let out = dir(work_dir);
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    extract(&bytes, &out)?;
    if !installed(work_dir) {
        return Err("bibliothèques FFmpeg absentes de l'archive".into());
    }
    log::info!("FFmpeg {VERSION} installé");
    Ok(())
}

/// Nom sous lequel garder un fichier de l'archive (`None` : ne pas l'extraire). Seules les
/// bibliothèques utiles et la licence sortent de l'archive ; jamais un exécutable.
fn wanted(path: &str) -> Option<String> {
    let name = path.rsplit('/').next()?;
    if name == "LICENSE.txt" {
        return Some(name.to_string());
    }
    if cfg!(windows) {
        LIBS.contains(&name).then(|| name.to_string())
    } else {
        // Fichier réel `libavcodec.so.62.28.104` gardé sous son nom court `libavcodec.so.62`.
        LIBS.iter().find(|l| name == **l || name.starts_with(&format!("{l}."))).map(|l| l.to_string())
    }
}

#[cfg(windows)]
fn extract(bytes: &[u8], out: &Path) -> Result<(), String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).map_err(|e| e.to_string())?;
        if let Some(name) = wanted(f.name()) {
            let mut data = Vec::new();
            f.read_to_end(&mut data).map_err(|e| e.to_string())?;
            std::fs::write(out.join(name), data).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn extract(bytes: &[u8], out: &Path) -> Result<(), String> {
    let mut tar_bytes = Vec::new();
    lzma_rs::xz_decompress(&mut std::io::Cursor::new(bytes), &mut tar_bytes).map_err(|e| format!("{e:?}"))?;
    let mut archive = tar::Archive::new(std::io::Cursor::new(tar_bytes));
    for entry in archive.entries().map_err(|e| e.to_string())? {
        let mut e = entry.map_err(|e| e.to_string())?;
        // Liens symboliques ignorés : le fichier réel est gardé sous le nom court.
        if !e.header().entry_type().is_file() {
            continue;
        }
        let path = e.path().map_err(|e| e.to_string())?.to_string_lossy().into_owned();
        if let Some(name) = wanted(&path) {
            let mut data = Vec::new();
            e.read_to_end(&mut data).map_err(|e| e.to_string())?;
            std::fs::write(out.join(name), data).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

// ── Structures C (FFmpeg 8.1, x86-64) ──────────────────────────────────────────────

#[repr(C)]
#[derive(Clone, Copy)]
struct AVRational {
    num: c_int,
    den: c_int,
}

#[repr(C)]
struct AVFormatContext {
    av_class: *const c_void,
    iformat: *const c_void,
    oformat: *const c_void,
    priv_data: *mut c_void,
    pb: *mut c_void,
    ctx_flags: c_int,
    nb_streams: c_uint,
    streams: *mut *mut AVStream,
    nb_stream_groups: c_uint,
    stream_groups: *mut c_void,
    nb_chapters: c_uint,
    chapters: *mut c_void,
    url: *mut c_char,
    start_time: i64,
    duration: i64,
    bit_rate: i64,
    packet_size: c_uint,
    max_delay: c_int,
    flags: c_int,
    probesize: i64,
    max_analyze_duration: i64,
    key: *const u8,
    keylen: c_int,
    nb_programs: c_uint,
    programs: *mut c_void,
    video_codec_id: c_int,
    audio_codec_id: c_int,
    subtitle_codec_id: c_int,
    data_codec_id: c_int,
    metadata: *mut c_void,
}

#[repr(C)]
struct AVStream {
    av_class: *const c_void,
    index: c_int,
    id: c_int,
    codecpar: *mut c_void,
    priv_data: *mut c_void,
    time_base: AVRational,
    start_time: i64,
    duration: i64,
    nb_frames: i64,
    disposition: c_int,
    discard: c_int,
    sample_aspect_ratio: AVRational,
    metadata: *mut c_void,
    avg_frame_rate: AVRational,
}

#[repr(C)]
struct AVPacket {
    buf: *mut c_void,
    pts: i64,
    dts: i64,
    data: *mut u8,
    size: c_int,
    stream_index: c_int,
}

#[repr(C)]
struct AVFrame {
    data: [*mut u8; 8],
    linesize: [c_int; 8],
    extended_data: *mut *mut u8,
    width: c_int,
    height: c_int,
    nb_samples: c_int,
    format: c_int,
}

#[repr(C)]
struct AVDictionaryEntry {
    key: *mut c_char,
    value: *mut c_char,
}

const AVMEDIA_TYPE_VIDEO: c_int = 0;
const AV_PIX_FMT_RGBA: c_int = 26;
const SWS_BILINEAR: c_int = 2;
const AV_DICT_IGNORE_SUFFIX: c_int = 2;
/// AVERROR(EAGAIN) : le décodeur attend d'autres paquets.
const EAGAIN: c_int = -11;

type OpenInput = unsafe extern "C" fn(*mut *mut AVFormatContext, *const c_char, *const c_void, *mut *mut c_void) -> c_int;
type FindStreamInfo = unsafe extern "C" fn(*mut AVFormatContext, *mut *mut c_void) -> c_int;
type FindBestStream = unsafe extern "C" fn(*mut AVFormatContext, c_int, c_int, c_int, *mut *const c_void, c_int) -> c_int;
type ReadFrame = unsafe extern "C" fn(*mut AVFormatContext, *mut AVPacket) -> c_int;
type CloseInput = unsafe extern "C" fn(*mut *mut AVFormatContext);
type AllocContext = unsafe extern "C" fn(*const c_void) -> *mut c_void;
type ParamsToContext = unsafe extern "C" fn(*mut c_void, *const c_void) -> c_int;
type Open2 = unsafe extern "C" fn(*mut c_void, *const c_void, *mut *mut c_void) -> c_int;
type SendPacket = unsafe extern "C" fn(*mut c_void, *const AVPacket) -> c_int;
type ReceiveFrame = unsafe extern "C" fn(*mut c_void, *mut AVFrame) -> c_int;
type FreeContext = unsafe extern "C" fn(*mut *mut c_void);
type PacketAlloc = unsafe extern "C" fn() -> *mut AVPacket;
type PacketUnref = unsafe extern "C" fn(*mut AVPacket);
type PacketFree = unsafe extern "C" fn(*mut *mut AVPacket);
type FrameAlloc = unsafe extern "C" fn() -> *mut AVFrame;
type FrameFree = unsafe extern "C" fn(*mut *mut AVFrame);
type DictGet = unsafe extern "C" fn(*const c_void, *const c_char, *const AVDictionaryEntry, c_int) -> *mut AVDictionaryEntry;
type SwsGetContext = unsafe extern "C" fn(c_int, c_int, c_int, c_int, c_int, c_int, c_int, *mut c_void, *mut c_void, *const f64) -> *mut c_void;
type SwsScale = unsafe extern "C" fn(*mut c_void, *const *const u8, *const c_int, c_int, c_int, *const *mut u8, *const c_int) -> c_int;
type SwsFree = unsafe extern "C" fn(*mut c_void);

/// Bibliothèques chargées (gardées ouvertes pour toute la session).
struct Api {
    libs: Vec<Library>,
}

impl Api {
    fn load(dir: &Path) -> Result<Api, String> {
        let mut libs = Vec::new();
        for l in LIBS {
            // SAFETY : bibliothèques FFmpeg vérifiées (empreinte de l'archive) ; leur
            // initialisation ne fait rien de particulier au chargement.
            libs.push(unsafe { Library::new(dir.join(l)) }.map_err(|e| format!("{l} : {e}"))?);
        }
        Ok(Api { libs })
    }

    /// Fonction `name` de la bibliothèque `lib` (index dans `LIBS`).
    fn sym<T>(&self, lib: usize, name: &[u8]) -> Result<Symbol<'_, T>, String> {
        // SAFETY : le type `T` correspond à la déclaration C de la fonction (en-têtes 8.1).
        unsafe { self.libs[lib].get::<T>(name) }.map_err(|e| e.to_string())
    }
}

const UTIL: usize = 0;
const SWSCALE: usize = 2;
const CODEC: usize = 3;
const FORMAT: usize = 4;

static API: OnceLock<Result<Arc<Api>, String>> = OnceLock::new();

fn api(work_dir: &Path) -> Result<Arc<Api>, String> {
    API.get_or_init(|| Api::load(&dir(work_dir)).map(Arc::new)).clone()
}

/// Vidéo lue : clip (images RGBA) et métadonnées du fichier et du flux vidéo.
pub struct Video {
    pub clip: Clip,
    pub metadata: Vec<(String, String)>,
    /// Vrai si la vidéo dépassait `MAX_FRAMES` images (la fin n'est pas chargée).
    pub truncated: bool,
}

/// Lit une vidéo, réduite à `max_width` pixels de large au plus. `progress` reçoit le
/// nombre d'images déjà lues.
pub fn open(work_dir: &Path, path: &Path, max_width: u32, progress: &dyn Fn(usize)) -> Result<Video, String> {
    let api = api(work_dir)?;
    let open_input: Symbol<OpenInput> = api.sym(FORMAT, b"avformat_open_input\0")?;
    let find_info: Symbol<FindStreamInfo> = api.sym(FORMAT, b"avformat_find_stream_info\0")?;
    let best_stream: Symbol<FindBestStream> = api.sym(FORMAT, b"av_find_best_stream\0")?;
    let read_frame: Symbol<ReadFrame> = api.sym(FORMAT, b"av_read_frame\0")?;
    let close_input: Symbol<CloseInput> = api.sym(FORMAT, b"avformat_close_input\0")?;
    let alloc_ctx: Symbol<AllocContext> = api.sym(CODEC, b"avcodec_alloc_context3\0")?;
    let params_to_ctx: Symbol<ParamsToContext> = api.sym(CODEC, b"avcodec_parameters_to_context\0")?;
    let open2: Symbol<Open2> = api.sym(CODEC, b"avcodec_open2\0")?;
    let send_packet: Symbol<SendPacket> = api.sym(CODEC, b"avcodec_send_packet\0")?;
    let receive_frame: Symbol<ReceiveFrame> = api.sym(CODEC, b"avcodec_receive_frame\0")?;
    let free_ctx: Symbol<FreeContext> = api.sym(CODEC, b"avcodec_free_context\0")?;
    let packet_alloc: Symbol<PacketAlloc> = api.sym(CODEC, b"av_packet_alloc\0")?;
    let packet_unref: Symbol<PacketUnref> = api.sym(CODEC, b"av_packet_unref\0")?;
    let packet_free: Symbol<PacketFree> = api.sym(CODEC, b"av_packet_free\0")?;
    let frame_alloc: Symbol<FrameAlloc> = api.sym(UTIL, b"av_frame_alloc\0")?;
    let frame_free: Symbol<FrameFree> = api.sym(UTIL, b"av_frame_free\0")?;
    let dict_get: Symbol<DictGet> = api.sym(UTIL, b"av_dict_get\0")?;
    let sws_get: Symbol<SwsGetContext> = api.sym(SWSCALE, b"sws_getContext\0")?;
    let sws_scale: Symbol<SwsScale> = api.sym(SWSCALE, b"sws_scale\0")?;
    let sws_free: Symbol<SwsFree> = api.sym(SWSCALE, b"sws_freeContext\0")?;

    let c_path = CString::new(path.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
    // SAFETY : appels de l'API publique de FFmpeg dans l'ordre documenté ; chaque objet
    // alloué est libéré par la fonction prévue, y compris en cas d'erreur (`cleanup`).
    unsafe {
        let mut fmt: *mut AVFormatContext = std::ptr::null_mut();
        if open_input(&mut fmt, c_path.as_ptr(), std::ptr::null(), std::ptr::null_mut()) < 0 || fmt.is_null() {
            return Err("fichier vidéo illisible".into());
        }
        let mut codec_ctx: *mut c_void = std::ptr::null_mut();
        let mut packet = packet_alloc();
        let mut frame = frame_alloc();
        let mut sws: *mut c_void = std::ptr::null_mut();
        let cleanup = |fmt: &mut *mut AVFormatContext, codec_ctx: &mut *mut c_void, packet: &mut *mut AVPacket, frame: &mut *mut AVFrame, sws: *mut c_void| {
            if !sws.is_null() {
                sws_free(sws);
            }
            frame_free(frame);
            packet_free(packet);
            if !codec_ctx.is_null() {
                free_ctx(codec_ctx);
            }
            close_input(fmt);
        };
        let result = (|| -> Result<Video, String> {
            if find_info(fmt, std::ptr::null_mut()) < 0 {
                return Err("flux vidéo introuvable".into());
            }
            let mut decoder: *const c_void = std::ptr::null();
            let index = best_stream(fmt, AVMEDIA_TYPE_VIDEO, -1, -1, &mut decoder, 0);
            if index < 0 || decoder.is_null() || index as c_uint >= (*fmt).nb_streams {
                return Err("aucun flux vidéo décodable".into());
            }
            let stream = *(*fmt).streams.add(index as usize);
            codec_ctx = alloc_ctx(decoder);
            if codec_ctx.is_null() || params_to_ctx(codec_ctx, (*stream).codecpar) < 0 || open2(codec_ctx, decoder, std::ptr::null_mut()) < 0 {
                return Err("décodeur vidéo indisponible".into());
            }
            let rate = (*stream).avg_frame_rate;
            let delay = if rate.num > 0 && rate.den > 0 { ((1000.0 * rate.den as f64 / rate.num as f64).round() as u32).max(1) } else { DEFAULT_DELAY_MS };
            let mut metadata = Vec::new();
            read_dict(&dict_get, (*fmt).metadata, &mut metadata);
            read_dict(&dict_get, (*stream).metadata, &mut metadata);
            let mut clip = Clip::default();
            let mut truncated = false;
            let mut out_size = (0, 0);
            let receive_all = |clip: &mut Clip, sws: &mut *mut c_void, out_size: &mut (i32, i32)| -> bool {
                while receive_frame(codec_ctx, frame) >= 0 {
                    let (w, h, fmt_pix) = ((*frame).width, (*frame).height, (*frame).format);
                    if w <= 0 || h <= 0 {
                        continue;
                    }
                    if sws.is_null() {
                        let ow = w.min(max_width.max(16) as c_int);
                        let oh = ((h as i64 * ow as i64) / w as i64).max(1) as c_int;
                        *out_size = (ow, oh);
                        *sws = sws_get(w, h, fmt_pix, ow, oh, AV_PIX_FMT_RGBA, SWS_BILINEAR, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
                        if sws.is_null() {
                            return false;
                        }
                    }
                    let (ow, oh) = *out_size;
                    let mut rgba = vec![0u8; (ow * oh * 4) as usize];
                    let dst = [rgba.as_mut_ptr(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()];
                    let stride = [ow * 4, 0, 0, 0];
                    sws_scale(*sws, (*frame).data.as_ptr() as *const *const u8, (*frame).linesize.as_ptr(), 0, h, dst.as_ptr(), stride.as_ptr());
                    if let Some(img) = image::RgbaImage::from_raw(ow as u32, oh as u32, rgba) {
                        clip.frames.push(Frame { image: Arc::new(img), delay_ms: delay });
                        progress(clip.len());
                    }
                    if clip.len() >= MAX_FRAMES {
                        return false;
                    }
                }
                true
            };
            while read_frame(fmt, packet) >= 0 {
                if (*packet).stream_index == index {
                    let r = send_packet(codec_ctx, packet);
                    if (r >= 0 || r == EAGAIN) && !receive_all(&mut clip, &mut sws, &mut out_size) {
                        truncated = clip.len() >= MAX_FRAMES;
                        packet_unref(packet);
                        break;
                    }
                }
                packet_unref(packet);
            }
            if !truncated {
                // Fin du fichier : le décodeur rend les images qu'il gardait encore.
                send_packet(codec_ctx, std::ptr::null());
                receive_all(&mut clip, &mut sws, &mut out_size);
            }
            if clip.is_empty() {
                return Err("aucune image décodée".into());
            }
            Ok(Video { clip, metadata, truncated })
        })();
        cleanup(&mut fmt, &mut codec_ctx, &mut packet, &mut frame, sws);
        result
    }
}

/// Entrées d'un dictionnaire de métadonnées FFmpeg (titre, date, appareil, encodeur…).
unsafe fn read_dict(dict_get: &Symbol<DictGet>, dict: *mut c_void, out: &mut Vec<(String, String)>) {
    if dict.is_null() {
        return;
    }
    let empty = c"";
    let mut prev: *const AVDictionaryEntry = std::ptr::null();
    loop {
        // SAFETY : `dict` vient de FFmpeg ; `prev` est l'entrée rendue au tour précédent.
        let e = unsafe { dict_get(dict, empty.as_ptr(), prev, AV_DICT_IGNORE_SUFFIX) };
        if e.is_null() {
            break;
        }
        // SAFETY : clé et valeur sont des chaînes C terminées par zéro (FFmpeg).
        let (k, v) = unsafe { (CStr::from_ptr((*e).key).to_string_lossy().into_owned(), CStr::from_ptr((*e).value).to_string_lossy().into_owned()) };
        out.push((k, v));
        prev = e;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_libraries_and_licence_leave_the_archive() {
        assert_eq!(wanted("x/LICENSE.txt").as_deref(), Some("LICENSE.txt"));
        assert!(wanted("x/bin/ffmpeg.exe").is_none() && wanted("x/bin/ffplay").is_none() && wanted("x/bin/ffprobe").is_none());
        if cfg!(windows) {
            assert_eq!(wanted("x/bin/avcodec-62.dll").as_deref(), Some("avcodec-62.dll"));
            assert!(wanted("x/bin/avfilter-11.dll").is_none(), "bibliothèque inutile");
        } else {
            assert_eq!(wanted("x/lib/libavcodec.so.62.28.104").as_deref(), Some("libavcodec.so.62"));
            assert!(wanted("x/lib/libavfilter.so.11.14.104").is_none());
        }
    }

    /// Lecture réelle d'une vidéo avec les bibliothèques installées (à lancer à la main :
    /// `RUSTY_PHOTO_FFMPEG_DATA=<dossier contenant ffmpeg-8.1> RUSTY_PHOTO_VIDEO=<fichier>`).
    #[test]
    #[ignore]
    fn decodes_a_real_video() {
        let data = PathBuf::from(std::env::var("RUSTY_PHOTO_FFMPEG_DATA").expect("dossier de données"));
        let file = PathBuf::from(std::env::var("RUSTY_PHOTO_VIDEO").expect("vidéo"));
        assert!(installed(&data));
        let v = open(&data, &file, 320, &|_| {}).expect("vidéo lue");
        assert!(v.clip.len() > 5, "{} images", v.clip.len());
        let (w, _) = v.clip.size();
        assert!(w <= 320);
        assert!(v.clip.fps() > 1.0);
    }

    /// Téléchargement réel depuis la copie publiée (≈ 80 Mo, à lancer à la main) :
    /// empreinte vérifiée, bibliothèques extraites, aucun exécutable.
    #[test]
    #[ignore]
    fn installs_from_the_published_copy() {
        let dir = std::env::temp_dir().join(format!("rusty_photo_ffmpeg_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        install(&dir, Arc::new(AtomicU64::new(0))).expect("installé");
        assert!(installed(&dir));
        let names: Vec<String> = std::fs::read_dir(super::dir(&dir)).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert!(names.iter().all(|n| !n.contains("ffmpeg") && !n.contains("ffplay") && !n.contains("ffprobe")), "{names:?}");
        let _ = std::fs::remove_dir_all(dir);
    }
}
