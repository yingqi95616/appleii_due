/*
 * Glue between the vendored Lin Ke-Fong z80emu core (in csrc/z80) and the
 * Rust Apple II bus.  We suppress the upstream z80user.h (which targets the zextest harness)
 * and provide bus callbacks that Rust translates onto the Apple II memory map.
 */

#include <stdint.h>
#include <stdlib.h>

#include "z80emu.h"

#define __Z80USER_INCLUDED__

extern uint8_t apple2_z80_read(void *context, uint16_t address);
extern int apple2_z80_write(void *context, uint16_t address, uint8_t value);
extern uint8_t apple2_z80_in(void *context, uint16_t port);
extern void apple2_z80_out(void *context, uint16_t port, uint8_t value);

#define Z80_READ_BYTE(address, x)                                              \
    do {                                                                       \
        (x) = apple2_z80_read((context), (uint16_t)((address) & 0xffff));      \
    } while (0)

#define Z80_FETCH_BYTE(address, x) Z80_READ_BYTE((address), (x))

#define Z80_READ_WORD(address, x)                                              \
    do {                                                                       \
        uint16_t __a = (uint16_t)((address) & 0xffff);                         \
        uint8_t __lo = apple2_z80_read((context), __a);                        \
        uint8_t __hi = apple2_z80_read((context), (uint16_t)(__a + 1));        \
        (x) = (uint16_t)(__lo | ((uint16_t)__hi << 8));                        \
    } while (0)

#define Z80_FETCH_WORD(address, x) Z80_READ_WORD((address), (x))

#define Z80_WRITE_BYTE(address, x)                                             \
    do {                                                                       \
        if (apple2_z80_write((context), (uint16_t)((address) & 0xffff),        \
                             (uint8_t)(x))) {                                  \
            number_cycles = 0;                                                 \
        }                                                                      \
    } while (0)

#define Z80_WRITE_WORD(address, x)                                             \
    do {                                                                       \
        uint16_t __a = (uint16_t)((address) & 0xffff);                         \
        int __switched = apple2_z80_write((context), __a, (uint8_t)(x));       \
        if (!__switched) {                                                     \
            __switched = apple2_z80_write((context), (uint16_t)(__a + 1),      \
                                          (uint8_t)((x) >> 8));                \
        }                                                                      \
        if (__switched) {                                                      \
            number_cycles = 0;                                                 \
        }                                                                      \
    } while (0)

#define Z80_READ_WORD_INTERRUPT(address, x)                                    \
    do {                                                                       \
        uint16_t __a = (uint16_t)((address) & 0xffff);                         \
        uint8_t __lo = apple2_z80_read((context), __a);                        \
        uint8_t __hi = apple2_z80_read((context), (uint16_t)(__a + 1));        \
        (x) = (uint16_t)(__lo | ((uint16_t)__hi << 8));                        \
    } while (0)

#define Z80_WRITE_WORD_INTERRUPT(address, x)                                   \
    do {                                                                       \
        uint16_t __a = (uint16_t)((address) & 0xffff);                         \
        apple2_z80_write((context), __a, (uint8_t)(x));                        \
        apple2_z80_write((context), (uint16_t)(__a + 1),                       \
                         (uint8_t)((x) >> 8));                                 \
    } while (0)

#define Z80_INPUT_BYTE(port, x)                                                \
    do {                                                                       \
        (x) = apple2_z80_in((context), (uint16_t)((port) & 0xff));             \
    } while (0)

#define Z80_OUTPUT_BYTE(port, x)                                               \
    do {                                                                       \
        apple2_z80_out((context), (uint16_t)((port) & 0xff), (uint8_t)(x));    \
    } while (0)

#include "z80emu.c"

typedef struct Z80_EMULATOR {
    Z80_STATE state;
} Z80_EMULATOR;

void *z80_create(void) {
    Z80_EMULATOR *emu = (Z80_EMULATOR *)calloc(1, sizeof(Z80_EMULATOR));
    if (emu != NULL) {
        Z80Reset(&emu->state);
    }
    return emu;
}

void z80_destroy(void *handle) {
    free(handle);
}

void z80_reset(void *handle) {
    Z80Reset(&((Z80_EMULATOR *)handle)->state);
}

int z80_emulate(void *handle, int number_cycles, void *context) {
    return Z80Emulate(&((Z80_EMULATOR *)handle)->state, number_cycles, context);
}

int z80_interrupt(void *handle, int data_on_bus, void *context) {
    return Z80Interrupt(&((Z80_EMULATOR *)handle)->state, data_on_bus, context);
}

int z80_non_maskable_interrupt(void *handle, void *context) {
    return Z80NonMaskableInterrupt(&((Z80_EMULATOR *)handle)->state, context);
}

int z80_status(void *handle) {
    return ((Z80_EMULATOR *)handle)->state.status;
}

int z80_get_pc(void *handle) {
    return ((Z80_EMULATOR *)handle)->state.pc;
}

void z80_set_pc(void *handle, int pc) {
    ((Z80_EMULATOR *)handle)->state.pc = pc & 0xffff;
}

int z80_get_reg_byte(void *handle, int index) {
    return ((Z80_EMULATOR *)handle)->state.registers.byte[index];
}

void z80_set_reg_byte(void *handle, int index, int value) {
    ((Z80_EMULATOR *)handle)->state.registers.byte[index] = (unsigned char)value;
}

int z80_get_reg_word(void *handle, int index) {
    return ((Z80_EMULATOR *)handle)->state.registers.word[index];
}

void z80_set_reg_word(void *handle, int index, int value) {
    ((Z80_EMULATOR *)handle)->state.registers.word[index] = (unsigned short)value;
}
