//! The timecode track of a QuickTime movie: one sample, the number of the
//! first frame.

use std::ptr::{self, NonNull};

use objc2::rc::Retained;
use objc2_av_foundation::{
    AVAssetWriter, AVAssetWriterInput, AVMediaTypeTimecode, AVTrackAssociationTypeTimecode,
};
use objc2_core_foundation::CFRetained;
use objc2_core_media::{
    CMBlockBuffer, CMFormatDescription, CMSampleBuffer, CMSampleTimingInfo, CMTime,
    CMTimeCodeFormatDescriptionCreate, kCMBlockBufferAssureMemoryNowFlag,
    kCMTimeCodeFlag_DropFrame, kCMTimeCodeFormatType_TimeCode32, kCMTimeInvalid,
};

use super::encode::writer_error;
use crate::MediaError;
use crate::export::EncodeSettings;
use crate::time::timecode_base;

fn check(status: i32) -> Result<(), MediaError> {
    if status == 0 {
        Ok(())
    } else {
        Err(MediaError::Platform {
            framework: "CoreMedia",
            message: format!("creating the timecode track: OSStatus {status}"),
        })
    }
}

pub(super) struct TimecodeInput {
    input: Retained<AVAssetWriterInput>,
    format: CFRetained<CMFormatDescription>,
    first: u32,
    duration: CMTime,
}

impl TimecodeInput {
    /// Adds the track `settings` ask for to a writer that has not started and
    /// ties it to `video`.
    pub fn add(
        writer: &AVAssetWriter,
        video: &AVAssetWriterInput,
        settings: &EncodeSettings,
    ) -> Result<Option<Self>, MediaError> {
        let rate = settings.frame_rate;
        let (Some(start), Ok(base)) = (settings.start_timecode, u8::try_from(timecode_base(rate)))
        else {
            return Ok(None);
        };
        // SAFETY: valid arguments; the statics are provided by AVFoundation.
        unsafe {
            let mut format = ptr::null();
            check(CMTimeCodeFormatDescriptionCreate(
                None,
                kCMTimeCodeFormatType_TimeCode32,
                CMTime::new(i64::from(rate.den), rate.num as i32),
                u32::from(base),
                if start.drop_frame {
                    kCMTimeCodeFlag_DropFrame
                } else {
                    0
                },
                None,
                NonNull::from(&mut format),
            ))?;
            let format =
                CFRetained::from_raw(NonNull::new(format.cast_mut()).expect("format on success"));
            let input = AVAssetWriterInput::assetWriterInputWithMediaType_outputSettings(
                AVMediaTypeTimecode.expect("timecode"),
                None,
            );
            input.setExpectsMediaDataInRealTime(false);
            input.setMediaTimeScale(rate.num as i32);
            if !writer.canAddInput(&input) {
                return Err(writer_error(writer, "cannot add the timecode track"));
            }
            writer.addInput(&input);
            video.addTrackAssociationWithTrackOfInput_type(&input, AVTrackAssociationTypeTimecode);
            Ok(Some(Self {
                input,
                format,
                first: u32::try_from(start.to_frame_number(rate)).unwrap_or(0),
                duration: settings.frames.map_or(kCMTimeInvalid, |frames| {
                    CMTime::new(frames as i64 * i64::from(rate.den), rate.num as i32)
                }),
            }))
        }
    }

    /// Writes the only sample into a started session.
    pub fn write(self, writer: &AVAssetWriter) -> Result<(), MediaError> {
        let number = self.first.to_be_bytes();
        // SAFETY: CoreMedia allocates and owns the block the number is copied
        // into; the sample retains it and the description.
        unsafe {
            let mut block = ptr::null_mut();
            check(CMBlockBuffer::create_with_memory_block(
                None,
                ptr::null_mut(),
                number.len(),
                None,
                ptr::null(),
                0,
                number.len(),
                kCMBlockBufferAssureMemoryNowFlag,
                NonNull::from(&mut block),
            ))?;
            let block = CFRetained::from_raw(NonNull::new(block).expect("block on success"));
            check(CMBlockBuffer::replace_data_bytes(
                NonNull::from(&number).cast(),
                &block,
                0,
                number.len(),
            ))?;
            let timing = CMSampleTimingInfo {
                duration: self.duration,
                presentationTimeStamp: CMTime::new(0, 1),
                decodeTimeStamp: kCMTimeInvalid,
            };
            let size = number.len();
            let mut sample = ptr::null_mut();
            check(CMSampleBuffer::create_ready(
                None,
                Some(&block),
                Some(&self.format),
                1,
                1,
                &timing,
                1,
                &size,
                NonNull::from(&mut sample),
            ))?;
            let sample: CFRetained<CMSampleBuffer> =
                CFRetained::from_raw(NonNull::new(sample).expect("sample on success"));
            if !self.input.appendSampleBuffer(&sample) {
                return Err(writer_error(writer, "cannot append the timecode"));
            }
            self.input.markAsFinished();
        }
        Ok(())
    }
}
