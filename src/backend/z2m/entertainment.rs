use std::collections::BTreeMap;
use std::num::NonZeroUsize;

use serde_json::json;

use hue::stream::HueStreamLightsV2;
use hue::zigbee::{
    EntertainmentZigbeeStream, HueEntFrameLightRecord, LightRecordMode,
    PHILIPS_HUE_ZIGBEE_VENDOR_ID,
};
use z2m::request::Z2mRequest;
use zcl::attr::ZclDataType;

use crate::backend::z2m::websocket::Z2mWebSocket;
use crate::error::ApiResult;

pub struct EntStream {
    pub stream: EntertainmentZigbeeStream,
    pub target: String,
    pub addrs: BTreeMap<String, Vec<u16>>,
    pub channels: BTreeMap<u8, (u16, LightRecordMode)>,
    /// Maximum number of light records in one message
    chunk_size: NonZeroUsize,
}

/// The most light records that fit in a 127-byte Zigbee radio frame. A real Hue
/// bridge also sends at most 10 per message.
const MAX_RECORDS_PER_MESSAGE: NonZeroUsize = NonZeroUsize::new(10).unwrap();

/// Split `records` into as few messages as possible, with sizes as even as
/// possible (e.g. 5 records with a chunk size of 4 become 3+2, not 4+1)
fn message_sizes(records: usize, chunk_size: NonZeroUsize) -> impl Iterator<Item = usize> {
    let messages = records.div_ceil(chunk_size.get());

    // the first few messages get one extra record each, to use up the remainder
    (0..messages).map(move |message| records / messages + usize::from(message < records % messages))
}

fn largest_message(records: usize, chunk_size: NonZeroUsize) -> usize {
    // the first message is never smaller than the others
    message_sizes(records, chunk_size).next().unwrap_or(0)
}

fn exceeds_message_limit(records: usize, chunk_size: NonZeroUsize) -> bool {
    largest_message(records, chunk_size) > MAX_RECORDS_PER_MESSAGE.get()
}

fn message_chunks<T>(items: &[T], chunk_size: NonZeroUsize) -> impl Iterator<Item = &[T]> {
    let mut rest = items;

    message_sizes(items.len(), chunk_size).map(move |size| {
        let (chunk, tail) = rest.split_at(size);
        rest = tail;
        chunk
    })
}

impl EntStream {
    #[must_use]
    pub fn new(
        counter: u32,
        target: &str,
        addrs: BTreeMap<String, Vec<u16>>,
        channels: BTreeMap<u8, (u16, LightRecordMode)>,
        chunk_size: Option<NonZeroUsize>,
    ) -> Self {
        Self {
            stream: EntertainmentZigbeeStream::new(counter),
            target: target.to_string(),
            addrs,
            channels,
            chunk_size: chunk_size.unwrap_or(MAX_RECORDS_PER_MESSAGE),
        }
    }

    #[must_use]
    pub fn z2m_set_entertainment_brightness(brightness: u8) -> Z2mRequest<'static> {
        Z2mRequest::Write {
            cluster: EntertainmentZigbeeStream::CLUSTER,
            payload: json!({
                EntertainmentZigbeeStream::CMD_LIGHT_BALANCE.to_string(): {
                    "manufacturerCode": PHILIPS_HUE_ZIGBEE_VENDOR_ID,
                    "type": ZclDataType::ZclU8 as u8,
                    "value": brightness,
                }
            }),
        }
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    #[must_use]
    pub fn generate_frame(&self, frame: &HueStreamLightsV2) -> Vec<HueEntFrameLightRecord> {
        let mut blks = vec![];
        match frame {
            HueStreamLightsV2::Rgb(rgb) => {
                for light in rgb {
                    let (xy, bright) = light.rgb.to_xy();

                    let brightness = (bright / 255.0 * 2047.0).clamp(1.0, 2047.0) as u16;
                    if let Some((chan, mode)) = self.channels.get(&light.channel) {
                        let raw = xy.to_quant();
                        let lrec = HueEntFrameLightRecord::new(*chan, brightness, *mode, raw);
                        blks.push(lrec);
                    }
                }
            }
            HueStreamLightsV2::Xy(xy) => {
                for light in xy {
                    let (xy, bright) = light.xy.to_xy();

                    let brightness = (bright / 255.0 * 2047.0).clamp(1.0, 2047.0) as u16;
                    if let Some((chan, mode)) = self.channels.get(&light.channel) {
                        let raw = xy.to_quant();
                        let lrec = HueEntFrameLightRecord::new(*chan, brightness, *mode, raw);
                        blks.push(lrec);
                    }
                }
            }
        }

        blks
    }

    /// Log how a frame with all channels is split, and warn if the messages would
    /// be too big
    fn log_message_plan(&self) {
        let records = self.channels.len();
        let messages = message_sizes(records, self.chunk_size).count();

        log::debug!(
            "Entertainment chunk size: {}, so {records} records are sent as {messages} message(s) per frame",
            self.chunk_size,
        );

        // Bifrost does not see when Zigbee2MQTT rejects a message as too long
        if exceeds_message_limit(records, self.chunk_size) {
            let largest = largest_message(records, self.chunk_size);
            log::warn!(
                "Entertainment frames of {records} records are sent in messages of up to \
                 {largest} records, but a Zigbee message holds at most \
                 {MAX_RECORDS_PER_MESSAGE} records, so Zigbee2MQTT will most likely reject \
                 them and the lights will not react. Set `streaming_chunk_size` to \
                 {MAX_RECORDS_PER_MESSAGE} or lower."
            );
        }
    }

    pub async fn start_stream(&mut self, z2mws: &mut Z2mWebSocket) -> ApiResult<()> {
        log::debug!("Entertainment addrs: {:#?}", &self.addrs);
        log::debug!("Entertainment channels: {:#?}", &self.channels);
        self.log_message_plan();
        for (dev, segments) in &self.addrs {
            let z2mreq = Self::z2m_set_entertainment_brightness(0xFE);
            z2mws.send(dev, &z2mreq).await?;

            if segments.len() <= 1 {
                continue;
            }

            let mapping = self.stream.segment_mapping(segments)?;
            z2mws.send_zigbee_message(dev, &mapping).await?;
        }

        Ok(())
    }

    pub async fn reset_stream(&mut self, z2mws: &mut Z2mWebSocket) -> ApiResult<()> {
        let reset = self.stream.reset()?;
        for topic in self.addrs.keys() {
            log::debug!("Sending reset to {topic}");
            z2mws.send_zigbee_message(topic, &reset).await?;
        }

        Ok(())
    }

    pub async fn frame(
        &mut self,
        z2mws: &mut Z2mWebSocket,
        frame: &HueStreamLightsV2,
    ) -> ApiResult<()> {
        let blks = self.generate_frame(frame);

        // Too many records in one message is rejected with MESSAGE_TOO_LONG, so
        // large frames are sent as several messages
        for chunk in message_chunks(&blks, self.chunk_size) {
            let message = self.stream.frame(chunk.to_vec())?;
            z2mws
                .send_entertainment_frame(&self.target, &message)
                .await?;
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::num::NonZeroUsize;

    use super::{
        EntStream, MAX_RECORDS_PER_MESSAGE, exceeds_message_limit, largest_message, message_chunks,
        message_sizes,
    };

    fn nonzero(size: usize) -> NonZeroUsize {
        NonZeroUsize::new(size).unwrap()
    }

    fn sizes(records: usize, chunk_size: usize) -> Vec<usize> {
        message_sizes(records, nonzero(chunk_size)).collect()
    }

    fn largest(records: usize, chunk_size: usize) -> usize {
        largest_message(records, nonzero(chunk_size))
    }

    fn exceeds(records: usize, chunk_size: usize) -> bool {
        exceeds_message_limit(records, nonzero(chunk_size))
    }

    #[test]
    fn an_empty_frame_is_not_sent() {
        assert_eq!(sizes(0, 4), Vec::<usize>::new());
    }

    #[test]
    fn a_frame_that_fits_is_one_message() {
        assert_eq!(sizes(1, 4), [1]);
        assert_eq!(sizes(3, 4), [3]);
        assert_eq!(sizes(4, 4), [4]);
    }

    #[test]
    fn messages_are_as_even_as_possible() {
        assert_eq!(sizes(5, 4), [3, 2]);
        assert_eq!(sizes(6, 4), [3, 3]);
        assert_eq!(sizes(8, 4), [4, 4]);
        assert_eq!(sizes(14, 4), [4, 4, 3, 3]);
        assert_eq!(sizes(14, 7), [7, 7]);
    }

    #[test]
    fn messages_respect_the_chunk_size() {
        for chunk_size in 1..=12 {
            for records in 0..=60 {
                let sizes = sizes(records, chunk_size);
                assert_eq!(sizes.iter().sum::<usize>(), records);
                assert!(sizes.iter().all(|n| (1..=chunk_size).contains(n)));
                assert_eq!(sizes.len(), records.div_ceil(chunk_size));
            }
        }
    }

    #[test]
    fn chunks_keep_the_original_order_and_the_message_sizes() {
        let items: Vec<usize> = (0..14).collect();
        for chunk_size in [1, 4, 7, 10, 16] {
            let chunks: Vec<&[usize]> = message_chunks(&items, nonzero(chunk_size)).collect();
            let lengths: Vec<usize> = chunks.iter().map(|chunk| chunk.len()).collect();
            assert_eq!(
                lengths,
                sizes(items.len(), chunk_size),
                "chunk size {chunk_size}"
            );
            assert_eq!(chunks.concat(), items, "chunk size {chunk_size}");
        }
    }

    #[test]
    fn signe_lamps_are_split_by_the_chunk_size() {
        // two Hue Signe lamps with 7 segments each: 14 records
        assert_eq!(sizes(14, 16), [14]);
        // with three more lights: 17 records
        assert_eq!(sizes(17, 9), [9, 8]);
        assert_eq!(sizes(17, 16), [9, 8]);
    }

    #[test]
    fn the_largest_message_of_a_frame() {
        assert_eq!(largest(17, 9), 9);
        assert_eq!(largest(14, 16), 14);
        assert_eq!(largest(24, 10), 8);
        assert_eq!(largest(0, 10), 0);
        // the first message is the largest
        for records in 0..=60 {
            let sizes = sizes(records, 7);
            assert_eq!(
                largest(records, 7),
                sizes.iter().copied().max().unwrap_or(0)
            );
        }
    }

    #[test]
    fn only_messages_of_more_than_the_maximum_exceed_the_limit() {
        // 14 records in one message of 14 are too many for a radio frame
        assert!(exceeds(14, 16));
        // but 17 records at the same chunk size are split into 9 + 8
        assert!(!exceeds(17, 16));
        // and exactly the maximum still fits
        assert!(!exceeds(10, 16));
        assert!(exceeds(11, 16));
    }

    #[test]
    fn no_message_is_larger_than_the_maximum_by_default() {
        for records in 0..=60 {
            assert!(
                largest(records, MAX_RECORDS_PER_MESSAGE.get()) <= MAX_RECORDS_PER_MESSAGE.get(),
                "{records} records"
            );
        }
        // such as the frame of 11 records that is too long for one message
        assert_eq!(sizes(11, MAX_RECORDS_PER_MESSAGE.get()), [6, 5]);
    }

    #[test]
    fn the_chunk_size_defaults_to_the_most_that_fits_in_a_message() {
        let stream = |chunk_size| {
            EntStream::new(0, "light", BTreeMap::new(), BTreeMap::new(), chunk_size).chunk_size
        };

        assert_eq!(stream(None), MAX_RECORDS_PER_MESSAGE);
        assert_eq!(stream(Some(nonzero(4))), nonzero(4));
    }
}
