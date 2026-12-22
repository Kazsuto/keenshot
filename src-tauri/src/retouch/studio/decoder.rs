//! Read one image at a time from the already protected MP4.
use windows::core::{Interface, Result, GUID};
use windows::Win32::{
    Foundation::{E_FAIL, E_INVALIDARG},
    Media::MediaFoundation::*,
    System::Com::StructuredStorage::PROPVARIANT,
    UI::Shell::SHCreateMemStream,
};
const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
pub struct Decoder {
    reader: IMFSourceReader,
    width: u32,
    height: u32,
}
impl Decoder {
    pub(super) fn limit_workers(&self) -> Result<()> {
        crate::media::preview_workers(&self.reader)
    }

    pub fn open(data: &[u8], width: u32, height: u32) -> Result<Self> {
        if data.is_empty()
            || data.len() > 4 << 20
            || width == 0
            || height == 0
            || width.max(height) > 4096
        {
            return Err(E_INVALIDARG.into());
        }
        // SAFETY: Media Foundation started, the stream owns its copy. Select video only.
        unsafe {
            let memory = SHCreateMemStream(Some(data)).ok_or(E_FAIL)?;
            let stream = MFCreateMFByteStreamOnStream(&memory)?;
            let mut attr = None;
            // On these MP4 portions MF_LOW_LATENCY repeats timestamp zero.
            MFCreateAttributes(&mut attr, 2)?;
            let attr = attr.ok_or(E_FAIL)?;
            for key in [
                MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING,
                MF_XVP_DISABLE_FRC,
            ] {
                attr.SetUINT32(&key, 1)?;
            }
            let reader = MFCreateSourceReaderFromByteStream(&stream, &attr)?;
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            reader.SetStreamSelection(VIDEO, true)?;
            let kind = MFCreateMediaType()?;
            kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            kind.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            kind.SetUINT64(&MF_MT_FRAME_SIZE, crate::media::pack(width, height))?;
            reader.SetCurrentMediaType(VIDEO, None, &kind)?;
            Ok(Self {
                reader,
                width,
                height,
            })
        }
    }

    pub fn rewind(&self) -> Result<()> {
        // SAFETY: Same COM apartment as the reader. A VT_I8 position
        // with GUID_NULL addresses the protected stream in 100 ns units.
        unsafe {
            self.reader
                .SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(0_i64))
        }
    }

    pub fn decode(&self) -> Result<Option<(i64, Vec<u8>)>> {
        // SAFETY: Read a single sample, verify dimensions and lengths before copying.
        unsafe {
            let reader = &self.reader;
            let (mut flags, mut time, mut sample) = (0, 0, None);
            reader.ReadSample(
                VIDEO,
                0,
                None,
                Some(&mut flags),
                Some(&mut time),
                Some(&mut sample),
            )?;
            if flags == MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 && sample.is_none() {
                return Ok(None);
            }
            // The first sample can announce the negotiated type. Check its
            // actual format and dimensions before every read, including that one.
            if flags & !(MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32) != 0 {
                return Err(E_FAIL.into());
            }
            let current = reader.GetCurrentMediaType(VIDEO)?;
            let size = current.GetUINT64(&MF_MT_FRAME_SIZE)?;
            if size >> 32 != u64::from(self.width)
                || size as u32 != self.height
                || current.GetGUID(&MF_MT_SUBTYPE)? != MFVideoFormat_RGB32
            {
                return Err(E_FAIL.into());
            }
            let sample = sample.ok_or(E_FAIL)?;
            let mut pixels = vec![0u8; (self.width * self.height * 4) as usize];
            let buf: IMF2DBuffer2 = sample.GetBufferByIndex(0)?.cast()?;
            let (mut first, mut stride, mut ptr, mut len) =
                (std::ptr::null_mut(), 0, std::ptr::null_mut(), 0);
            buf.Lock2DSize(
                MF2DBuffer_LockFlags_Read,
                &mut first,
                &mut stride,
                &mut ptr,
                &mut len,
            )?;
            for (i, row) in pixels.chunks_exact_mut(self.width as usize * 4).enumerate() {
                let src = first.wrapping_offset(i as isize * stride as isize);
                if ptr.is_null()
                    || stride.unsigned_abs() < self.width * 4
                    || (src as usize)
                        .wrapping_sub(ptr as usize)
                        .saturating_add(row.len())
                        > len as usize
                {
                    buf.Unlock2D()?;
                    return Err(E_FAIL.into());
                }
                row.copy_from_slice(std::slice::from_raw_parts(src, row.len()));
            }
            buf.Unlock2D()?;
            Ok(Some((time, pixels)))
        }
    }
}
