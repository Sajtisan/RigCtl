use rigctl_ipc::{Request, Response};
use tokio::{
    io::BufReader,
    net::{
        UnixStream,
        unix::{OwnedReadHalf, OwnedWriteHalf},
    },
};

use super::codec::{RequestReadError, ResponseWriteError, read_request, write_response};

pub struct IpcConnection {
    reader: BufReader<OwnedReadHalf>,
    writer: OwnedWriteHalf,
}

impl IpcConnection {
    pub(crate) fn into_parts(self) -> (BufReader<OwnedReadHalf>, OwnedWriteHalf) {
        (self.reader, self.writer)
    }

    pub(crate) fn new(stream: UnixStream) -> Self {
        let (read_half, write_half) = stream.into_split();

        Self {
            reader: BufReader::new(read_half),
            writer: write_half,
        }
    }

    pub async fn read_request(&mut self) -> Result<Option<Request>, RequestReadError> {
        read_request(&mut self.reader).await
    }

    /// Production-boundary decoding. A Close outcome requires the owner to drop
    /// this connection; Reply can be written before reading the next request.
    /// The legacy read_request helper retains its original low-level behavior.
    pub async fn read_validated_request(
        &mut self,
    ) -> Result<Option<super::RequestValidation>, RequestReadError> {
        let Some(frame) = super::framing::read_frame(&mut self.reader).await? else {
            return Ok(None);
        };
        Ok(Some(super::validate_request(&frame)))
    }

    pub async fn send_response(&mut self, response: &Response) -> Result<(), ResponseWriteError> {
        write_response(&mut self.writer, response).await
    }
}
