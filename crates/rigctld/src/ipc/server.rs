use std::{
    env, fs, io,
    os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
};

use tokio::net::UnixListener;

use super::connection::IpcConnection;

const RUNTIME_DIRECTORY_NAME: &str = "rigctl";
const SOCKET_FILE_NAME: &str = "rigctld.sock";

pub struct IpcServer {
    // Close the listener before the ownership guard's Drop removes the path.
    listener: UnixListener,
    socket: OwnedSocket,
}

impl IpcServer {
    pub fn bind_defaults() -> io::Result<Self> {
        let runtime_dir = default_runtime_dir()?;
        Self::bind(runtime_dir)
    }

    pub fn bind(runtime_dir: impl AsRef<Path>) -> io::Result<Self> {
        let runtime_dir = runtime_dir.as_ref();
        fs::create_dir_all(runtime_dir)?;
        fs::set_permissions(runtime_dir, fs::Permissions::from_mode(0o700))?;

        let socket_path = runtime_dir.join(SOCKET_FILE_NAME);
        let listener = UnixListener::bind(&socket_path)?;
        let metadata = fs::symlink_metadata(&socket_path)?;
        let socket = OwnedSocket {
            path: socket_path,
            device: metadata.dev(),
            inode: metadata.ino(),
            armed: true,
        };

        if let Err(error) = fs::set_permissions(&socket.path, fs::Permissions::from_mode(0o600)) {
            drop(listener);
            return Err(error);
        }

        Ok(Self { listener, socket })
    }

    pub async fn accept(&self) -> io::Result<IpcConnection> {
        let (stream, _) = self.listener.accept().await?;

        Ok(IpcConnection::new(stream))
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket.path
    }

    /// Close the listener and report errors removing its owned pathname.
    pub fn shutdown(self) -> io::Result<()> {
        let Self {
            listener,
            mut socket,
        } = self;
        drop(listener);
        socket.cleanup()
    }
}

struct OwnedSocket {
    path: PathBuf,
    device: u64,
    inode: u64,
    armed: bool,
}

impl OwnedSocket {
    fn cleanup(&mut self) -> io::Result<()> {
        if !self.armed {
            return Ok(());
        }

        match fs::symlink_metadata(&self.path) {
            Ok(metadata)
                if metadata.file_type().is_socket()
                    && metadata.dev() == self.device
                    && metadata.ino() == self.inode =>
            {
                match fs::remove_file(&self.path) {
                    Ok(()) => {}
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(self.cleanup_error(error)),
                }
            }
            Ok(_) => {} // A replacement object belongs to someone else.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(self.cleanup_error(error)),
        }

        self.armed = false;
        Ok(())
    }

    fn cleanup_error(&self, error: io::Error) -> io::Error {
        io::Error::new(error.kind(), format!("cleaning up IPC socket: {error}"))
    }
}

impl Drop for OwnedSocket {
    fn drop(&mut self) {
        let _ = self.cleanup();
    }
}

fn default_runtime_dir() -> io::Result<PathBuf> {
    let xdg_runtime_dir = env::var_os("XDG_RUNTIME_DIR").ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "XDG_RUNTIME_DIR environment variable is not set",
        )
    })?;
    Ok(PathBuf::from(xdg_runtime_dir).join(RUNTIME_DIRECTORY_NAME))
}
