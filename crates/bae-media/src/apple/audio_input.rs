//! The AVAssetWriter audio input accepts interleaved PCM tagged with its sample clock.
use super::encode::{any, dict, writer_error};
use crate::export::AudioEncodeSettings;
use crate::{AudioBuffer, MediaError};
use objc2::rc::Retained;
use objc2_av_foundation::{AVAssetWriter, AVAssetWriterInput, AVMediaTypeAudio};
use objc2_avf_audio::{
    AVEncoderBitRateKey, AVFormatIDKey, AVLinearPCMBitDepthKey, AVLinearPCMIsBigEndianKey,
    AVLinearPCMIsFloatKey, AVLinearPCMIsNonInterleaved, AVNumberOfChannelsKey, AVSampleRateKey,
};
use objc2_core_audio_types::{
    AudioStreamBasicDescription, kAudioFormatFlagIsFloat, kAudioFormatFlagIsPacked,
    kAudioFormatLinearPCM, kAudioFormatMPEG4AAC,
};
use objc2_core_foundation::CFRetained;
use objc2_core_media::{
    CMAudioFormatDescriptionCreate, CMAudioSampleBufferCreateReadyWithPacketDescriptions,
    CMBlockBuffer, CMFormatDescription, CMSampleBuffer, CMTime, kCMBlockBufferAssureMemoryNowFlag,
};
use objc2_foundation::NSNumber;
use std::ptr::{self, NonNull};

fn check(status: i32) -> Result<(), MediaError> {
    if status == 0 {
        Ok(())
    } else {
        Err(MediaError::Platform {
            framework: "CoreMedia",
            message: format!("creating PCM sample buffer: OSStatus {status}"),
        })
    }
}

pub(super) struct AudioInput {
    pub input: Retained<AVAssetWriterInput>,
    format: CFRetained<CMFormatDescription>,
    frames: i64,
}
impl AudioInput {
    pub fn add(writer: &AVAssetWriter, settings: &AudioEncodeSettings) -> Result<Self, MediaError> {
        let channels = u32::from(settings.channels);
        let mut description = AudioStreamBasicDescription {
            mSampleRate: f64::from(settings.sample_rate),
            mFormatID: kAudioFormatLinearPCM,
            mFormatFlags: kAudioFormatFlagIsPacked | kAudioFormatFlagIsFloat,
            mBytesPerPacket: channels * 4,
            mFramesPerPacket: 1,
            mBytesPerFrame: channels * 4,
            mChannelsPerFrame: channels,
            mBitsPerChannel: 32,
            mReserved: 0,
        };
        // SAFETY: all arrays, output pointers and format objects live through their calls.
        unsafe {
            let mut format = ptr::null();
            check(CMAudioFormatDescriptionCreate(
                None,
                NonNull::from(&mut description),
                0,
                ptr::null(),
                0,
                ptr::null(),
                None,
                NonNull::from(&mut format),
            ))?;
            let format =
                CFRetained::from_raw(NonNull::new(format.cast_mut()).expect("format on success"));
            let pcm = crate::pcm::Pcm::from_codec(&settings.codec);
            let codec = NSNumber::new_u32(if pcm.is_some() {
                kAudioFormatLinearPCM
            } else {
                kAudioFormatMPEG4AAC
            });
            let rate = NSNumber::new_u32(settings.sample_rate);
            let count = NSNumber::new_u32(channels);
            let bits = NSNumber::new_u32(192_000);
            let depth = NSNumber::new_u32(pcm.map_or(24, |p| u32::from(p.bits())));
            let float = NSNumber::new_bool(pcm.is_some_and(|p| p.is_float()));
            let no = NSNumber::new_bool(false);
            let mut properties = vec![
                (AVFormatIDKey.expect("audio format"), any(&*codec)),
                (AVSampleRateKey.expect("sample rate"), any(&*rate)),
                (AVNumberOfChannelsKey.expect("channels"), any(&*count)),
            ];
            if pcm.is_some() {
                properties.extend([
                    (AVLinearPCMBitDepthKey.unwrap(), any(&*depth)),
                    (AVLinearPCMIsFloatKey.unwrap(), any(&*float)),
                    (AVLinearPCMIsBigEndianKey.unwrap(), any(&*no)),
                    (AVLinearPCMIsNonInterleaved.unwrap(), any(&*no)),
                ]);
            } else if channels == 2 && settings.sample_rate >= 44_100 {
                // Other rates and mono: the encoder's own bit rate (192 kbps
                // is out of range for them).
                properties.push((AVEncoderBitRateKey.expect("bit rate"), any(&*bits)));
            }
            let output = dict(&properties);
            let input = AVAssetWriterInput::assetWriterInputWithMediaType_outputSettings(
                AVMediaTypeAudio.expect("audio"),
                Some(&output),
            );
            input.setExpectsMediaDataInRealTime(false);
            if !writer.canAddInput(&input) {
                return Err(writer_error(writer, "cannot add movie audio input"));
            }
            writer.addInput(&input);
            Ok(Self {
                input,
                format,
                frames: 0,
            })
        }
    }

    pub fn append(&mut self, writer: &AVAssetWriter, pcm: &AudioBuffer) -> Result<(), MediaError> {
        let count = pcm.frames();
        if count == 0 {
            return Ok(());
        }
        let size = std::mem::size_of_val(pcm.samples.as_slice());
        // SAFETY: CoreMedia allocates its own block; the copy completes before the source
        // slice goes out of scope. An appended sample retains its block and description.
        unsafe {
            let mut block = ptr::null_mut();
            check(CMBlockBuffer::create_with_memory_block(
                None,
                ptr::null_mut(),
                size,
                None,
                ptr::null(),
                0,
                size,
                kCMBlockBufferAssureMemoryNowFlag,
                NonNull::from(&mut block),
            ))?;
            let block = CFRetained::from_raw(NonNull::new(block).expect("block on success"));
            check(CMBlockBuffer::replace_data_bytes(
                NonNull::from(&pcm.samples[0]).cast(),
                &block,
                0,
                size,
            ))?;
            let mut sample = ptr::null_mut();
            let pts = CMTime::new(self.frames, pcm.sample_rate as i32);
            check(CMAudioSampleBufferCreateReadyWithPacketDescriptions(
                None,
                &block,
                &self.format,
                count as isize,
                pts,
                ptr::null(),
                NonNull::from(&mut sample),
            ))?;
            let sample: CFRetained<CMSampleBuffer> =
                CFRetained::from_raw(NonNull::new(sample).expect("sample on success"));
            if !self.input.appendSampleBuffer(&sample) {
                return Err(writer_error(writer, "cannot append PCM samples"));
            }
        }
        self.frames += count as i64;
        Ok(())
    }
}
