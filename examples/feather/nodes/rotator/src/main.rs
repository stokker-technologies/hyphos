/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// The rotator image: a Feather with a motor wing whose two steppers run on the second core.

#![no_std]
#![no_main]

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use defmt::info;
use defmt_rtt as _;
use embassy_executor::Spawner;
use panic_probe as _;
use static_cell::StaticCell;

// Local Imports
use hyphos_board_feather_rp2040::{
    self as board, FeatherRp2040Rfm95, Hardware, Wing,
    radio::LoraRadio,
    wings::{
        Motor, MotorFeatherWing,
        motor::{self, pca9685::StepperPort},
    },
};
use hyphos_core::{
    boot::Boot,
    firmware::Firmware,
    link::{LinkManager, usb::UsbLink},
    node::{self, Node as _},
    peripheral::{self, Optional, Required},
};
use hyphos_node_rotator::{LANES, Rotator};

/* === Constants === */

const UNCONFIGURED: motor::Config = motor::Config {
    mechanics: motor::Mechanics {
        full_steps: 200,
        microsteps: motor::Microsteps::Four,
        reversed: false,
    },
    power: motor::Power { moving: 0, holding: 0 },
};
static NODE: StaticCell<node::Runtime<Rotator, board::Storage, board::Platform>> = StaticCell::new();
static LINKS: StaticCell<Links> = StaticCell::new();
static WING: StaticCell<board::MotorWing> = StaticCell::new();
static COMMANDS: [motor::Commands; LANES.len()] = [motor::Commands::new(), motor::Commands::new()];
static COMPLETIONS: [motor::Completions; 2] = [motor::Completions::new(), motor::Completions::new()];

/* === Macros === */

/* === Type Aliases === */

type Links = LinkManager<board::UsbReader, board::UsbWriter, board::RadioLink>;

type NodeFirmware = Firmware<Rotator, board::Storage, board::Platform, board::UsbReader, board::UsbWriter, board::RadioLink>;

// Rotator serves its own operations only with the motor wing up.
type Peripherals = (Optional<LoraRadio>, Required<MotorFeatherWing>);

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

/* === Private Functions === */

// Boot and serving are separate tasks: the boot's temporaries would otherwise widen the stack frame of every later
// poll of the serving task.
#[embassy_executor::main]
async fn main(spawner: Spawner) {
    peripheral::verified::<FeatherRp2040Rfm95, Peripherals>();
    let hardware = defmt::unwrap!(Hardware::new().wing(Wing::Motor(Motor::standard())).validate());
    let mut board = board::Board::start(spawner, Rotator::METADATA.identifier, hardware).await;
    let node_id = board.identity.node;
    let mut boot = Boot::new();
    let radio = defmt::unwrap!(boot.initialize::<Optional<LoraRadio>>(board.radio.take()).await);
    let wing = defmt::unwrap!(boot.initialize::<Required<MotorFeatherWing>>(board.take_motor()).await);
    let boot = boot.seal();
    defmt::assert!(boot.declares::<Peripherals>());
    let motors = [motor::Handle::new(&COMMANDS[0]), motor::Handle::new(&COMMANDS[1])];
    let role = Rotator::initialize(&boot, motors, [&COMPLETIONS[0], &COMPLETIONS[1]]);
    let runtime = NODE
        .init_with(|| node::Runtime::compose(board.identity, node::storage::FlashStorage::new(board.flash), board.platform, boot, role));

    info!("rotator ready id={}", node_id.0);

    if let Some(wing) = wing {
        let (wing_runner, [port_a, port_b]) = WING.init(wing).into_steppers();
        let steppers = [
            motor::Stepper::new(port_a, UNCONFIGURED, COMMANDS[0].receiver(), COMPLETIONS[0].sender()),
            motor::Stepper::new(port_b, UNCONFIGURED, COMMANDS[1].receiver(), COMPLETIONS[1].sender()),
        ];
        // Motion residents run on core 1 by explicit policy: step timing
        // must stay isolated from USB, radio, and display load on core 0.
        board.secondary_core.start(move |motor_spawner| {
            let [stepper_a, stepper_b] = steppers;
            motor_spawner.spawn(defmt::unwrap!(stepper_task(stepper_a)));
            motor_spawner.spawn(defmt::unwrap!(stepper_task(stepper_b)));
            motor_spawner.spawn(defmt::unwrap!(wing_task(wing_runner)));
        });
    }

    let (usb_reader, usb_writer) = board.usb;
    let firmware = Firmware::new(runtime, LINKS.init_with(|| LinkManager::new(UsbLink::new(usb_reader, usb_writer), radio)));
    spawner.spawn(defmt::unwrap!(serve(firmware)));
}

#[embassy_executor::task]
async fn serve(firmware: NodeFirmware) -> ! {
    firmware.run().await
}

#[embassy_executor::task(pool_size = 2)]
async fn stepper_task(mut stepper: motor::Stepper<StepperPort>) -> ! {
    stepper.run().await
}

#[embassy_executor::task]
async fn wing_task(mut wing: board::MotorRunner) -> ! {
    wing.run().await
}

/* === Tests === */
