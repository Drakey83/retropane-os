//! A card swapped during a game: GPIO12 moves with its owner frozen, the
//! interrupt layer serves it, and the shell asks when the game is over.
use rp_hal_api::RegisterBus;
use rp_hal_pxa27x::soc::{Dispatch, Edge, GpioEdges, Intc, irq};
use std::{cell::RefCell, collections::HashMap, rc::Rc};
const GEDR: usize = 0x48;
const GRER: usize = 0x30;
const GFER: usize = 0x3C;
#[derive(Clone, Default)]
struct Block(Rc<RefCell<HashMap<usize, u32>>>);
impl RegisterBus for Block {
    fn read32(&mut self, o: usize) -> u32 {
        *self.0.borrow().get(&o).unwrap_or(&0)
    }
    fn write32(&mut self, o: usize, v: u32) {
        let old = self.read32(o);
        // the edge status is write 1 to clear
        let v = if o == GEDR { old & !v } else { v };
        self.0.borrow_mut().insert(o, v);
    }
}
impl Block {
    /// The card's line moves: latched only where detection is on.
    fn line_moves(&self, pin: u8) {
        let (mut b, bit) = (self.clone(), 1u32 << pin);
        if (b.read32(GRER) | b.read32(GFER)) & bit != 0 {
            let v = b.read32(GEDR) | bit;
            self.0.borrow_mut().insert(GEDR, v);
        }
    }
    fn pending(&self) -> u64 {
        if self.clone().read32(GEDR) != 0 {
            1 << irq::GPIO_X
        } else {
            0
        }
    }
}
fn game(d: &mut Dispatch, block: &Block) {
    let mut intc = Intc(Block::default());
    for _ in 0..2 {
        // out, then the other card in
        block.line_moves(12);
        d.handle(
            &mut intc,
            &mut GpioEdges(block.clone()),
            block.pending(),
            &mut |_| {},
        );
    }
}
#[test]
fn a_card_swapped_in_a_game_is_seen_after_it() {
    let (mut d, block) = (Dispatch::new(), Block::default());
    assert!(d.claim_gpio(94));
    assert!(d.watch_gpio(12));
    GpioEdges(block.clone()).arm(12, Edge::Both);
    game(&mut d, &block);
    assert!(d.gpio_moved(12), "the swap was missed");
}
