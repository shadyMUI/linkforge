//! ADB transports: USB bulk endpoints and TCP.
//!
//! USB uses the ADB interface (class `0xFF`, subclass `0x42`, protocol `0x01`)
//! with the first bulk IN and bulk OUT endpoints. TCP is used after
//! `tcpip:<port>` is activated and for emulators.

use async_trait::async_trait;
use nusb::descriptors::TransferType;
use nusb::io::{EndpointRead, EndpointWrite};
use nusb::transfer::{Bulk, In, Out};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::error::AdbError;

/// Byte transport under the ADB packet layer.
#[async_trait]
pub trait Transport: Send {
    /// Fill `buf` completely.
    async fn read_exact(&mut self, buf: &mut [u8]) -> Result<(), AdbError>;
    /// Write all bytes.
    async fn write_all(&mut self, buf: &[u8]) -> Result<(), AdbError>;
    /// Close the transport.
    async fn shutdown(&mut self) -> Result<(), AdbError>;
}

/// ADB over TCP (`adb tcpip 5555` or an emulator).
#[derive(Debug)]
pub struct TcpTransport {
    stream: TcpStream,
}

impl TcpTransport {
    /// Connect to `host:port`.
    pub async fn connect(address: &str) -> Result<Self, AdbError> {
        let stream = TcpStream::connect(address).await?;
        stream.set_nodelay(true)?;
        Ok(Self { stream })
    }
}

#[async_trait]
impl Transport for TcpTransport {
    async fn read_exact(&mut self, buf: &mut [u8]) -> Result<(), AdbError> {
        self.stream.read_exact(buf).await?;
        Ok(())
    }

    async fn write_all(&mut self, buf: &[u8]) -> Result<(), AdbError> {
        self.stream.write_all(buf).await?;
        self.stream.flush().await?;
        Ok(())
    }

    async fn shutdown(&mut self) -> Result<(), AdbError> {
        self.stream.shutdown().await?;
        Ok(())
    }
}

/// ADB over the phone's USB bulk endpoints.
pub struct UsbTransport {
    _interface: nusb::Interface,
    reader: EndpointRead<Bulk>,
    writer: EndpointWrite<Bulk>,
}

impl std::fmt::Debug for UsbTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UsbTransport").finish_non_exhaustive()
    }
}

impl UsbTransport {
    /// Open the first attached ADB interface that this program can use.
    ///
    /// Another program, for example an ADB server, may own one of the phones.
    /// The error of the last phone is returned only when none works.
    pub async fn open() -> Result<Self, AdbError> {
        let devices = nusb::list_devices()
            .await
            .map_err(|err| AdbError::Usb(err.to_string()))?;

        let mut failure = AdbError::NoDevice;
        for info in devices {
            let Some(interface) = info
                .interfaces()
                .find(|intf| intf.class() == 0xff && intf.subclass() == 0x42 && intf.protocol() == 0x01)
            else {
                continue;
            };
            match Self::open_interface(&info, interface.interface_number()).await {
                Ok(transport) => return Ok(transport),
                Err(error) => {
                    tracing::debug!(%error, "cannot use this ADB interface");
                    failure = error;
                }
            }
        }
        Err(failure)
    }

    async fn open_interface(
        info: &nusb::DeviceInfo,
        interface_number: u8,
    ) -> Result<Self, AdbError> {
        let device = info
            .open()
            .await
            .map_err(|err| AdbError::Usb(err.to_string()))?;
        let interface = device
            .claim_interface(interface_number)
            .await
            .map_err(|err| AdbError::Usb(err.to_string()))?;

        let mut bulk_in = None;
        let mut bulk_out = None;
        if let Some(descriptor) = interface.descriptor() {
            for endpoint in descriptor.endpoints() {
                if endpoint.transfer_type() != TransferType::Bulk {
                    continue;
                }
                let address = endpoint.address();
                if address & 0x80 != 0 {
                    bulk_in.get_or_insert(address);
                } else {
                    bulk_out.get_or_insert(address);
                }
            }
        }
        let (Some(bulk_in), Some(bulk_out)) = (bulk_in, bulk_out) else {
            return Err(AdbError::Usb(
                "ADB interface has no bulk IN/OUT endpoint pair".into(),
            ));
        };
        tracing::debug!(
            interface = interface_number,
            bulk_in = format_args!("{bulk_in:#04x}"),
            bulk_out = format_args!("{bulk_out:#04x}"),
            "claiming the ADB interface"
        );

        let reader = interface
            .endpoint::<Bulk, In>(bulk_in)
            .map_err(|err| AdbError::Usb(err.to_string()))?
            .reader(16 * 1024);
        let writer = interface
            .endpoint::<Bulk, Out>(bulk_out)
            .map_err(|err| AdbError::Usb(err.to_string()))?
            .writer(16 * 1024);
        Ok(Self {
            _interface: interface,
            reader,
            writer,
        })
    }
}

#[async_trait]
impl Transport for UsbTransport {
    async fn read_exact(&mut self, buf: &mut [u8]) -> Result<(), AdbError> {
        self.reader.read_exact(buf).await?;
        Ok(())
    }

    async fn write_all(&mut self, buf: &[u8]) -> Result<(), AdbError> {
        self.writer.write_all(buf).await?;
        self.writer.flush().await?;
        Ok(())
    }

    async fn shutdown(&mut self) -> Result<(), AdbError> {
        self.writer.flush().await?;
        Ok(())
    }
}
