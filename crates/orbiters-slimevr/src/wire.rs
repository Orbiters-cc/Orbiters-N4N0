//! SolarXR on the wire: FlatBuffers messages behind their length.

use solarxr_protocol::{data_feed::*, datatypes::*, driver_protocol::*, flatbuffers::*, rpc::*, MessageBundle, MessageBundleArgs};
use std::io::{self, Read};

#[cfg(unix)]
pub type Stream = std::os::unix::net::UnixStream;
#[cfg(windows)]
pub type Stream = uds_windows::UnixStream;

/// The server refuses longer ones, and has none.
const LONGEST: usize = 256 * 1024;

type Builder = FlatBufferBuilder<'static>;
type Message = WIPOffset<UnionWIPOffset>;

fn frame(mut b: Builder, bundle: MessageBundleArgs) -> Vec<u8> {
    let root = MessageBundle::create(&mut b, &bundle);
    b.finish(root, None);
    let data = b.finished_data();
    let mut out = ((data.len() + 4) as u32).to_le_bytes().to_vec();
    out.extend_from_slice(data);
    out
}

/// `number`: names the request, so that its answer can be told apart.
pub fn driver(kind: DriverMessage, number: Option<u32>, make: impl FnOnce(&mut Builder) -> Message) -> Vec<u8> {
    let mut b = Builder::new();
    let message = Some(make(&mut b));
    let header = DriverMessageHeader::create(&mut b, &DriverMessageHeaderArgs { tx_id: number, reply_to: None, message_type: kind, message });
    let all = Some(b.create_vector(&[header]));
    frame(b, MessageBundleArgs { driver_msgs: all, ..Default::default() })
}

pub fn rpc(kind: RpcMessage, make: impl FnOnce(&mut Builder) -> Message) -> Vec<u8> {
    let mut b = Builder::new();
    let message = Some(make(&mut b));
    let header = RpcMessageHeader::create(&mut b, &RpcMessageHeaderArgs { tx_id: None, reply_to: None, message_type: kind, message });
    let all = Some(b.create_vector(&[header]));
    frame(b, MessageBundleArgs { rpc_msgs: all, ..Default::default() })
}

pub fn handshake() -> Vec<u8> {
    driver(DriverMessage::HandshakeRequest, Some(1), |b| {
        let name = Some(b.create_string("N4N0"));
        let wanted = BoneMaskArgs { body_part: true, rotation: true, tail_position: true, linear_velocity: true, angular_velocity: true, ..Default::default() };
        let mask = Some(BoneMask::create(b, &wanted));
        HandshakeRequest::create(b, &HandshakeRequestArgs { driver_name: name, bone_mask: mask }).as_union_value()
    })
}

/// The trackers and what can be reset, twice a second; `taps`: a hundred times, with how each is moved, so that a tap on one is felt.
pub fn feed(taps: bool) -> Vec<u8> {
    use device_data::*;
    use tracker_data::*;
    let mut b = Builder::new();
    let tracker = Some(TrackerDataMask::create(&mut b, &TrackerDataMaskArgs { info: true, status: true, linear_acceleration: taps, ..Default::default() }));
    let device = Some(DeviceDataMask::create(&mut b, &DeviceDataMaskArgs { device_data: true, tracker_data: tracker }));
    let args = DataFeedConfigArgs { minimum_time_since_last: if taps { 10 } else { 500 }, data_mask: device, server_guards_mask: true, ..Default::default() };
    let one = DataFeedConfig::create(&mut b, &args);
    let feeds = Some(b.create_vector(&[one]));
    let start = StartDataFeed::create(&mut b, &StartDataFeedArgs { data_feeds: feeds }).as_union_value();
    let header = DataFeedMessageHeader::create(&mut b, &DataFeedMessageHeaderArgs { message_type: DataFeedMessage::StartDataFeed, message: Some(start) });
    let all = Some(b.create_vector(&[header]));
    frame(b, MessageBundleArgs { data_feed_msgs: all, ..Default::default() })
}

/// The next message's bytes, into `buffer`. An error of kind `InvalidData`: this is not the protocol.
pub fn next(mut stream: &Stream, buffer: &mut Vec<u8>) -> io::Result<()> {
    let mut length = [0; 4];
    stream.read_exact(&mut length)?;
    let length = (u32::from_le_bytes(length) as usize).checked_sub(4).filter(|l| *l <= LONGEST).ok_or(io::ErrorKind::InvalidData)?;
    buffer.resize(length, 0);
    stream.read_exact(buffer)
}

/// None: another version's, or none at all.
pub fn read(bytes: &[u8]) -> Option<MessageBundle<'_>> {
    root::<MessageBundle>(bytes).ok()
}
