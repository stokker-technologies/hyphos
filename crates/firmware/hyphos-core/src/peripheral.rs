/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Boards and peripherals: what hardware a node declares, and the build-time checks that keep it from damaging itself.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use core::{future::Future, marker::PhantomData};

// Third Party Imports

// Local Imports
use crate::boot::Outcome;
use hyphos_protocol::{contract::Metadata, peripheral::MAX_PERIPHERALS};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/// What a pin can do, as a set.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Capabilities(u8);

/// One header position on a board: its role, the GPIO behind it, and what it can do.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PinDefinition {
    pub role: Role,

    /// The microcontroller GPIO wired to this role.
    pub gpio: u8,

    pub capabilities: Capabilities,

    /// The board uses this pin itself (radio, flash, boot button), so no peripheral may claim it.
    pub reserved: bool,
}

/// The supply a peripheral tolerates and the current it may draw from the board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Electrical {
    /// The lowest logic voltage the peripheral accepts, in millivolts.
    pub min_mv: u16,

    /// The highest logic voltage the peripheral accepts, in millivolts.
    pub max_mv: u16,

    /// The most current it draws from the board's logic supply, in milliamps.
    pub current_ma: u16,
}

/// One peripheral as a node declares it, flattened for the build-time checks.
#[derive(Clone, Copy, Debug)]
pub struct Declaration {
    pub metadata: Metadata,

    pub claims: &'static [Claim],

    pub electrical: Electrical,

    pub required: bool,
}

/// A peripheral the node cannot run without: if it does not initialize, the node serves only runtime operations.
pub struct Required<P>(PhantomData<P>);

/// A peripheral the node runs without: if it does not initialize, it is skipped and reported.
pub struct Optional<P>(PhantomData<P>);

/* === Enums === */

/// A `FeatherWing` header position. Peripherals claim roles, and each board maps roles to its own GPIO, so a peripheral
/// driver is portable across boards with the Feather header.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Role {
    Tx,
    Rx,
    Sda,
    Scl,
    Sck,
    Mosi,
    Miso,
    A0,
    A1,
    A2,
    A3,
    A4,
    A5,
    D4,
    D5,
    D6,
    D9,
    D10,
    D11,
    D12,
    D13,
    D24,
    D25,
}

/// The level a claimed pin holds whenever its peripheral is not driving it: before `initialize`, after `finalize`,
/// and when its peripheral is absent or faulted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Level {
    HighImpedance,
    PullUp,
    PullDown,
    Low,
    High,
}

/// One electrical resource a peripheral uses.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Claim {
    /// A header pin, exclusively, held at `safe` while the peripheral is not driving it.
    Pin { role: Role, safe: Level, needs: Capabilities },

    /// An address on the shared I2C bus, exclusively.
    I2c { address: u8 },

    /// A share of the SPI bus; its chip select is a separate `Pin` claim.
    Spi,
}

/* === Traits === */

/// A board: its header pins, logic supply and current budget. Implemented by the consumer for the board they build on.
pub trait Board {
    const METADATA: Metadata;

    /// Every header position the board has; a role it lacks cannot be claimed.
    const PINS: &'static [PinDefinition];

    /// I2C addresses the board itself occupies.
    const RESERVED_I2C: &'static [u8] = &[];

    /// The board's logic voltage, in millivolts.
    const IO_VOLTAGE_MV: u16;

    /// The current the board's logic supply can give peripherals, in milliamps.
    const CURRENT_BUDGET_MA: u16;
}

/// A device attached to the board, with a Harmos lifecycle. Implemented by the consumer for each wing or device.
pub trait Peripheral {
    const METADATA: Metadata;

    /// Everything it uses; checked against the board and the node's other peripherals when the firmware builds.
    const CLAIMS: &'static [Claim];

    const ELECTRICAL: Electrical = Electrical::LOGIC_3V3;

    /// The move-only bus and pin handles the board gives it, once.
    type Resources;

    /// What the node receives once it is up.
    type Ready;

    type Fault: defmt::Format;

    /// Probes and configures the device. `Absent` and `Faulted` leave its pins at their safe levels.
    fn initialize(resources: Self::Resources) -> impl Future<Output = Outcome<Self::Ready, Self::Fault>>;

    /// Returns the device to its safe state; its owner calls this before giving it up.
    fn finalize(ready: &mut Self::Ready) -> impl Future<Output = ()> {
        let _ = ready;
        core::future::ready(())
    }
}

/// One entry of a node's peripheral list: [`Required`] or [`Optional`].
pub trait Declared {
    type Peripheral: Peripheral;

    const REQUIRED: bool;

    const DECLARATION: Declaration = Declaration {
        metadata: <Self::Peripheral as Peripheral>::METADATA,
        claims: <Self::Peripheral as Peripheral>::CLAIMS,
        electrical: <Self::Peripheral as Peripheral>::ELECTRICAL,
        required: Self::REQUIRED,
    };
}

/// A node's peripherals in boot order: a tuple of [`Required`] and [`Optional`] entries.
pub trait Peripherals {
    const DECLARATIONS: &'static [Declaration];
}

/* === Implementations === */

impl Capabilities {
    pub const DIGITAL: Self = Self(1);
    pub const ANALOG: Self = Self(1 << 1);
    pub const PWM: Self = Self(1 << 2);
    pub const NONE: Self = Self(0);

    #[must_use]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

impl Electrical {
    /// A 3.3 V logic device drawing nothing worth budgeting.
    pub const LOGIC_3V3: Self = Self {
        min_mv: 3_000,
        max_mv: 3_600,
        current_ma: 0,
    };

    #[must_use]
    pub const fn drawing(self, current_ma: u16) -> Self {
        Self { current_ma, ..self }
    }
}

impl Level {
    /// Whether the pin drives an output at this level, as opposed to only biasing an input.
    #[must_use]
    pub const fn drives(self) -> bool {
        matches!(self, Self::Low | Self::High)
    }
}

impl<P: Peripheral> Declared for Required<P> {
    type Peripheral = P;
    const REQUIRED: bool = true;
}

impl<P: Peripheral> Declared for Optional<P> {
    type Peripheral = P;
    const REQUIRED: bool = false;
}

impl Peripherals for () {
    const DECLARATIONS: &'static [Declaration] = &[];
}

macro_rules! peripherals_tuple {
    ($($name:ident),+) => {
        impl<$($name: Declared),+> Peripherals for ($($name,)+) {
            const DECLARATIONS: &'static [Declaration] = &[$($name::DECLARATION),+];
        }
    };
}

peripherals_tuple!(A);
peripherals_tuple!(A, B);
peripherals_tuple!(A, B, C);
peripherals_tuple!(A, B, C, D);
peripherals_tuple!(A, B, C, D, E);
peripherals_tuple!(A, B, C, D, E, F);
peripherals_tuple!(A, B, C, D, E, F, G);
peripherals_tuple!(A, B, C, D, E, F, G, H);

/* === Public Functions === */

/// Fails the build when `P` cannot safely share board `B`. Call it once from the firmware's entry point; the check
/// runs at compile time, and at run time the call does nothing. Two wings answering on one I2C address do not build:
///
/// ```compile_fail
/// use hyphos_core::{boot::Outcome, peripheral::*};
/// use hyphos_protocol::contract::Metadata;
///
/// struct Feather;
/// impl Board for Feather {
///     const METADATA: Metadata = Metadata::new("acme.feather", "Feather");
///     const PINS: &'static [PinDefinition] = &[
///         PinDefinition { role: Role::Sda, gpio: 2, capabilities: Capabilities::DIGITAL, reserved: false },
///         PinDefinition { role: Role::Scl, gpio: 3, capabilities: Capabilities::DIGITAL, reserved: false },
///     ];
///     const IO_VOLTAGE_MV: u16 = 3_300;
///     const CURRENT_BUDGET_MA: u16 = 500;
/// }
///
/// macro_rules! wing {
///     ($name:ident, $id:literal) => {
///         struct $name;
///         impl Peripheral for $name {
///             const METADATA: Metadata = Metadata::new($id, "Wing");
///             const CLAIMS: &'static [Claim] = &[Claim::I2c { address: 0x60 }];
///             type Resources = ();
///             type Ready = ();
///             type Fault = ();
///             async fn initialize((): ()) -> Outcome<(), ()> { Outcome::Ready(()) }
///         }
///     };
/// }
/// wing!(MotorWing, "acme.motor_wing");
/// wing!(ServoWing, "acme.servo_wing");
///
/// verified::<Feather, (Required<MotorWing>, Optional<ServoWing>)>();
/// ```
pub const fn verified<B: Board, P: Peripherals>() {
    const { verify(B::PINS, B::RESERVED_I2C, B::IO_VOLTAGE_MV, B::CURRENT_BUDGET_MA, P::DECLARATIONS) }
}

/// The level `role` holds when nothing drives it: its claim's safe level, or high impedance when unclaimed.
#[must_use]
pub const fn safe_level(declarations: &[Declaration], role: Role) -> Level {
    let mut index = 0;
    while index < declarations.len() {
        let claims = declarations[index].claims;
        let mut claim = 0;
        while claim < claims.len() {
            if let Claim::Pin { role: claimed, safe, .. } = claims[claim]
                && claimed as u8 == role as u8
            {
                return safe;
            }
            claim += 1;
        }
        index += 1;
    }
    Level::HighImpedance
}

/// The checks behind [`verified`]; panics, which fail the build in const context, name the first problem.
///
/// # Panics
///
/// When a declaration claims a missing, reserved or already claimed pin, a pin lacking a needed capability, a taken
/// I2C address, a voltage the board does not supply, or more current than the board provides; or when there are
/// more peripherals than a node reports, or two share an identifier.
pub const fn verify(pins: &[PinDefinition], reserved_i2c: &[u8], io_voltage_mv: u16, budget_ma: u16, declarations: &[Declaration]) {
    assert!(declarations.len() <= MAX_PERIPHERALS, "a node declares more peripherals than it can report");
    let mut used_pins = [false; ROLES];
    let mut used_addresses = [false; 128];
    let mut index = 0;
    while index < reserved_i2c.len() {
        assert!(reserved_i2c[index] < 128, "a board reserves an I2C address above 0x7F");
        used_addresses[reserved_i2c[index] as usize] = true;
        index += 1;
    }

    let mut current_ma: u32 = 0;
    let mut index = 0;
    while index < declarations.len() {
        let declaration = &declarations[index];
        let mut other = 0;
        while other < index {
            assert!(!same(declarations[other].metadata.identifier, declaration.metadata.identifier), "two peripherals share an identifier");
            other += 1;
        }
        let electrical = declaration.electrical;
        assert!(
            electrical.min_mv <= io_voltage_mv && io_voltage_mv <= electrical.max_mv,
            "a peripheral does not tolerate the board's logic voltage"
        );
        current_ma += electrical.current_ma as u32;

        let mut claim = 0;
        while claim < declaration.claims.len() {
            match declaration.claims[claim] {
                Claim::Pin { role, needs, .. } => {
                    let Some(pin) = find(pins, role) else {
                        panic!("a peripheral claims a pin the board does not have");
                    };
                    assert!(!pin.reserved, "a peripheral claims a pin the board reserves for itself");
                    assert!(pin.capabilities.contains(needs), "a pin lacks a capability its peripheral needs");
                    assert!(!used_pins[role as usize], "two peripherals claim the same pin");
                    used_pins[role as usize] = true;
                }
                Claim::I2c { address } => {
                    assert!(address < 128, "a peripheral claims an I2C address above 0x7F");
                    assert!(find(pins, Role::Sda).is_some() && find(pins, Role::Scl).is_some(), "the board has no I2C bus");
                    assert!(!used_addresses[address as usize], "two devices share an I2C address");
                    used_addresses[address as usize] = true;
                }
                Claim::Spi => {
                    assert!(
                        find(pins, Role::Sck).is_some() && find(pins, Role::Mosi).is_some() && find(pins, Role::Miso).is_some(),
                        "the board has no SPI bus"
                    );
                }
            }
            claim += 1;
        }
        index += 1;
    }
    assert!(current_ma <= budget_ma as u32, "the peripherals draw more current than the board supplies");
}

/* === Private Functions === */

const ROLES: usize = Role::D25 as usize + 1;

const fn find(pins: &[PinDefinition], role: Role) -> Option<PinDefinition> {
    let mut index = 0;
    while index < pins.len() {
        if pins[index].role as u8 == role as u8 {
            return Some(pins[index]);
        }
        index += 1;
    }
    None
}

const fn same(left: &str, right: &str) -> bool {
    let (left, right) = (left.as_bytes(), right.as_bytes());
    if left.len() != right.len() {
        return false;
    }
    let mut index = 0;
    while index < left.len() {
        if left[index] != right[index] {
            return false;
        }
        index += 1;
    }
    true
}

/* === Tests === */

#[cfg(test)]
mod tests {
    use super::*;

    const DIGITAL: Capabilities = Capabilities::DIGITAL;

    const PINS: &[PinDefinition] = &[
        PinDefinition {
            role: Role::Sda,
            gpio: 2,
            capabilities: DIGITAL,
            reserved: false,
        },
        PinDefinition {
            role: Role::Scl,
            gpio: 3,
            capabilities: DIGITAL,
            reserved: false,
        },
        PinDefinition {
            role: Role::D5,
            gpio: 5,
            capabilities: DIGITAL,
            reserved: false,
        },
        PinDefinition {
            role: Role::D6,
            gpio: 6,
            capabilities: DIGITAL.with(Capabilities::PWM),
            reserved: false,
        },
        PinDefinition {
            role: Role::D13,
            gpio: 13,
            capabilities: DIGITAL,
            reserved: true,
        },
        PinDefinition {
            role: Role::A0,
            gpio: 26,
            capabilities: DIGITAL.with(Capabilities::ANALOG),
            reserved: false,
        },
    ];

    const fn declaration(identifier: &'static str, claims: &'static [Claim]) -> Declaration {
        Declaration {
            metadata: Metadata::new(identifier, "Test"),
            claims,
            electrical: Electrical::LOGIC_3V3,
            required: false,
        }
    }

    const D5: Claim = Claim::Pin {
        role: Role::D5,
        safe: Level::PullUp,
        needs: DIGITAL,
    };
    const D5_ANALOG: Claim = Claim::Pin {
        role: Role::D5,
        safe: Level::PullUp,
        needs: Capabilities::ANALOG,
    };
    const D6_PWM: Claim = Claim::Pin {
        role: Role::D6,
        safe: Level::PullUp,
        needs: Capabilities::PWM,
    };
    const D13: Claim = Claim::Pin {
        role: Role::D13,
        safe: Level::PullUp,
        needs: DIGITAL,
    };
    const D24: Claim = Claim::Pin {
        role: Role::D24,
        safe: Level::PullUp,
        needs: DIGITAL,
    };

    fn check(declarations: &[Declaration]) {
        verify(PINS, &[0x10], 3_300, 100, declarations);
    }

    #[test]
    fn compatible_peripherals_pass() {
        check(&[
            declaration("acme.buttons", &[D5, Claim::I2c { address: 0x3C }]),
            declaration("acme.dimmer", &[D6_PWM, Claim::I2c { address: 0x60 }]),
        ]);
        let declarations = [declaration("acme.buttons", &[D5])];
        assert_eq!(safe_level(&declarations, Role::D5), Level::PullUp);
        assert_eq!(safe_level(&declarations, Role::D6), Level::HighImpedance);
    }

    #[test]
    #[should_panic(expected = "two peripherals claim the same pin")]
    fn pin_claimed_twice() {
        check(&[declaration("acme.a", &[D5]), declaration("acme.b", &[D5])]);
    }

    #[test]
    #[should_panic(expected = "two devices share an I2C address")]
    fn address_claimed_twice() {
        check(&[declaration("acme.a", &[Claim::I2c { address: 0x3C }]), declaration("acme.b", &[Claim::I2c { address: 0x3C }])]);
    }

    #[test]
    #[should_panic(expected = "two devices share an I2C address")]
    fn board_address_claimed() {
        check(&[declaration("acme.a", &[Claim::I2c { address: 0x10 }])]);
    }

    #[test]
    #[should_panic(expected = "reserves for itself")]
    fn reserved_pin_claimed() {
        check(&[declaration("acme.a", &[D13])]);
    }

    #[test]
    #[should_panic(expected = "does not have")]
    fn missing_pin_claimed() {
        check(&[declaration("acme.a", &[D24])]);
    }

    #[test]
    #[should_panic(expected = "lacks a capability")]
    fn capability_missing() {
        check(&[declaration("acme.a", &[D5_ANALOG])]);
    }

    #[test]
    #[should_panic(expected = "logic voltage")]
    fn voltage_mismatch() {
        let mut five_volt = declaration("acme.a", &[]);
        five_volt.electrical = Electrical {
            min_mv: 4_500,
            max_mv: 5_500,
            current_ma: 0,
        };
        check(&[five_volt]);
    }

    #[test]
    #[should_panic(expected = "more current")]
    fn current_exceeded() {
        let mut hungry = declaration("acme.a", &[]);
        hungry.electrical = Electrical::LOGIC_3V3.drawing(60);
        let mut other = declaration("acme.b", &[]);
        other.electrical = Electrical::LOGIC_3V3.drawing(60);
        check(&[hungry, other]);
    }

    #[test]
    #[should_panic(expected = "share an identifier")]
    fn identifier_twice() {
        check(&[declaration("acme.a", &[]), declaration("acme.a", &[])]);
    }
}
