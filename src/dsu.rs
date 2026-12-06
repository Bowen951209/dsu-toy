use std::{
    mem::ManuallyDrop,
    net::SocketAddr,
    str::FromStr,
    sync::{Arc, atomic::AtomicBool},
    thread::JoinHandle,
};

use bevy::prelude::*;
use pad_motion::{
    client::{
        Client,
        ClientEvent::{self},
        DsClient as _,
    },
    protocol::{ControllerData, ControllerDataRequest, ControllerInfo, DeviceType, SlotState},
    server::{DsServer as _, Server},
};

// The IDs are just some random numbers I picked
pub const SERVER_ID: u32 = 1537351548;
pub const CLIENT_ID: u32 = 72818005;

pub type DsuServer = DsuThread<Arc<Server>>;
pub type DsuClient = DsuThread<Arc<Client>>;

#[derive(Resource)]
pub struct DsuThread<E: EndPoint> {
    endpoint: E,
    running: Arc<AtomicBool>,
    join_handle: ManuallyDrop<JoinHandle<()>>,
}

impl DsuServer {
    pub fn start_server(addr: SocketAddr) -> std::io::Result<Self> {
        info!("Starting DSU server. Sever ID = {SERVER_ID:#x}, Address = {addr}.");

        let server = Arc::new(Server::new(Some(SERVER_ID), Some(addr))?);
        let running = Arc::new(AtomicBool::new(true));
        let join_handle = server.clone().start(running.clone());

        server.update_controller_info(ControllerInfo {
            slot_state: SlotState::Connected,
            device_type: DeviceType::FullGyro,
            ..Default::default()
        });

        Ok(Self {
            endpoint: server,
            running,
            join_handle: ManuallyDrop::new(join_handle),
        })
    }

    pub fn send_data(&self, slot: u8, data: ControllerData) {
        self.endpoint.update_controller_data(slot, data);
    }
}

impl DsuClient {
    pub fn start_client(server_addr: SocketAddr) -> std::io::Result<Self> {
        let client_addr = SocketAddr::from_str("0.0.0.0:0").unwrap();
        info!("Starting DSU client (id = {CLIENT_ID:#x}). Target server address = {server_addr}");

        // let client = Arc::new(Client::new(Some(CLIENT_ID), None, Some(server_address))?);
        let client = Arc::new(Client::new(
            Some(CLIENT_ID),
            Some(client_addr),
            Some(server_addr),
        )?);
        let running = Arc::new(AtomicBool::new(true));
        let join_handle = client.clone().start(running.clone());

        Ok(Self {
            endpoint: client,
            running,
            join_handle: ManuallyDrop::new(join_handle),
        })
    }

    pub fn request_data(&self, slot: u8) -> std::io::Result<()> {
        self.endpoint
            .request_controller_data(ControllerDataRequest::SlotNumber(slot))
    }

    pub fn next_event(&self) -> Option<ClientEvent> {
        self.endpoint.next_event()
    }
}

impl<E: EndPoint> Drop for DsuThread<E> {
    fn drop(&mut self) {
        use std::sync::atomic::Ordering;

        self.running.store(false, Ordering::SeqCst);

        // SAFETY: drop will only be called once, this field will not get read
        let handle = unsafe { ManuallyDrop::take(&mut self.join_handle) };
        handle.join().expect("DSU thread should return nothing.");

        info!("The DSU thread is closed.");
    }
}

pub trait EndPoint {}
impl EndPoint for Arc<Server> {}
impl EndPoint for Arc<Client> {}
