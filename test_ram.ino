// This is an APPLE II/II+ emulator on Arduino DUE
// Written by: Qi Ying (qi.ying@gmail.com)

#pragma GCC push_options
//#pragma GCC optimize ("O3")
//#pragma GCC optimize ("unroll-loops")
#pragma GCC optimize ("fast-math")
#pragma GCC optimize ("lto")

#include "disk.h"
extern drivedisk drivedisk1;
extern drivedisk drivedisk2;
char diskimage[13];

// disk drive LED
#define DRIVE_LED 13

extern uint8_t driveload(drivedisk *disk, char *filename);
extern void softreset();
extern uint8_t getdskfile(char *f, int i);
extern void show_cpu_freq();
extern void soundinit();
extern void reset_graphics();
extern void driveinit();
extern void joystickinit();
extern void reset6502();
extern void video_scanner();
extern void exec6502(int32_t tickcount);

#include <UTFT.h>
extern UTFT myGLCD; // HX8347I is the controler model

// Require keyboard control library
#include <KeyboardController.h>
USBHost usb;
KeyboardController keyboard(usb);

// used to calculate CPU KHz
unsigned long clocktotal;
unsigned long tstart, tend;
unsigned long clocktotalZ80;

uint8_t curkey = 0;
uint8_t icardok;

bool mixed_mode = 1;                        /* whether graphics in mixed mode */
uint8_t igrpg;                          /* display video memory page */
int8_t disp_mode;                      /* display mode 0=graphics 1=text */
int8_t disp_mode_old;                      /* display mode 0=graphics 1=text */
uint8_t igrpg_old;
bool bHIRES;
bool bVIDEO_REFRESH = 1;
uint8_t videobyte;
bool bFreqdisp=1;

#define DISKIIROM_ADDR   6   // address mapping of the DISKII rom (0xC600) 
#define Z80ROM_ADDR      4   // Z80 in slot 4
#define DISKIIROM_START  0xC600

// RAM and Bank-switched RAM
#define RAM_SIZE 64*1024
#define BANK2_RAM_SIZE 4*1024
#define BANK_ROM 1
#define BANK1 0
#define BANK2 2
 
uint8_t RAM[64 * 1024]; /* main memory */
uint8_t *BANK2RAM;  /* BANK2, use memory allocated for C000-CFFF in RAM */
uint8_t dfswitch;   /* indicting which ram to use (reading)*/
uint8_t dfswitchwr; /* writing */

// timer
#include <DueTimer.h>

// joystick
#define V33_REF A7
#define JOYSTICK1_X  A3    // select the input pin for the potentiometer
#define JOYSTICK1_Y  A2    // select the input pin for the potentiometer
#define JOYSTICK0_X  A1    // select the input pin for the potentiometer
#define JOYSTICK0_Y  A0    // select the input pin for the potentiometer
int jy0_x_0, jy0_y_0;      // adjustment of joystick x y to reach neutral position
int jy1_x_0, jy1_y_0;      // adjustment of joystick x y to reach neutral position

// push buttons
#include <Button.h>
Button button1(9);        // pin for the first button
Button button2(10);       // 2nd
Button button3(11);       // 3rd

// sound
#define SPEAKER_PIN 8
uint8_t speakerpin_toggle;
extern uint8_t drivemotorflag1;
extern uint8_t drivemotorflag2;

//#include "zextest.h"
//#include "z80emu.h"
//#define MAXIMUM_STRING_LENGTH 100
//ZEXTEST z80cpu;
uint8_t whichcpu;   // 0 = 6502, 1 = Z80
//#define Z80_EXIST 1;

void clearram() {
  uint32_t i;
  uint8_t a, b;
  for (i = 0; i < RAM_SIZE; i++) RAM[i] = 0;
  for (i = 0; i < BANK2_RAM_SIZE; i++) BANK2RAM[i] = 0;
}

extern "C" char* sbrk(int incr);
int freeMemory() {
  char top;
  return &top - reinterpret_cast<char*>(sbrk(0));
}

void setup() {
  Serial.begin(9600);
  Serial.println("DUE free RAM: " + String(freeMemory(), DEC));

  button1.begin();

  BANK2RAM = &RAM[0xc000];   // the $C000-$CFFF region is used for mapping I/O
  // thus we use the phyiscal memory allocated there as BANK2 RAM
  // which is between $D000-$DFFF

  clearram();                // init RAM, clear all to zero

  reset_graphics();          // get LCD ready

  pinMode(DRIVE_LED, OUTPUT); // turn off the LED light
  digitalWrite(DRIVE_LED, LOW);

  driveinit();               // prepare disk drives
  
  if (icardok) {
    int iselect = getdskfile(diskimage, 1);
    if (iselect != 0) {
      driveload(&drivedisk1, diskimage);
      delay(50);
      iselect = 0;
      iselect = getdskfile(diskimage, 2);
      if (iselect != 0)
        driveload(&drivedisk2, diskimage);
    } else {
      icardok = false;
    }
  }

  reset_graphics();          // get LCD ready
  soundinit();               // set up speaker port
  joystickinit();

  dfswitch = BANK_ROM;      // Read from ROM
  dfswitchwr = BANK2;       // write to BANK1+BANK2
  reset6502();

  // attach the APPLE II RAM to the Z80 CPU
  // and perform a reset
  //z80cpu.memory=RAM;
  //Z80Reset(&z80cpu.state);
  //z80cpu.state.pc = 0x01;
  //z80cpu.is_done = 0;

//  context.state.status = ;

  // 6502 runs first
  whichcpu = 0;           
  
  clocktotal = 0;
  clocktotalZ80 = 0;
  
  /* setup timer interrupt to refresh screen */
  Timer1.attachInterrupt(video_scanner);
  Timer1.setPeriod(75);
  Timer1.start();

  tstart = millis();
}

void loop() {

//  if (!whichcpu) {
    exec6502(10000);
    clocktotal += 10000;    
    if (clocktotal > 1e6 && bFreqdisp ) {
      tend = millis();
      show_cpu_freq((float)clocktotal / float(tend - tstart));
      clocktotal = 0;
      tstart = millis();
    }

//  } else {
//    Z80Emulate(&z80cpu.state, 80000, &z80cpu);
//    Serial.println(z80cpu.state.pc,HEX);
//    clocktotalZ80 += 80000;
//    if (clocktotalZ80 > 1e6) {
//      tend = millis();
//      show_cpu_freq((float)clocktotalZ80 / float(tend - tstart));
//      clocktotalZ80 = 0;
//      tstart = millis();
//    }
//  }
  
  usb.Task();

  /* enable keyboard from serial */
  //    if (Serial.available()) {
  //      curkey = Serial.read();
  //     if (curkey == 0x7f) curkey=0x88-0x80; // change back space to "<-" key
  //     curkey |= (1ULL<<7);  // set the highest bit to 1
  //   }
}

// USB keyboard press processing
void keyPressed() {
  int iselect;
  curkey = keyboard.getKey();
  if (curkey > 0) {  // it is a regular key
    if (curkey == 0x7f) { 
      curkey = 0x88 - 0x80; // change back space to "<-" key
    } else if (curkey >= 0x61 && curkey <= 0x7a) {
      curkey -= 0x20; // convert to lower case letters
    }
    curkey |= (1ULL << 7); // set the highest bit to 1
    return;
  } else {
    switch (keyboard.getOemKey()) {
      case 79:
        curkey = 0x95;    // back and forward arrow key
        return;
      case 80:
        curkey = 0x88;
        return;
      case 69:  /* F12: soft reset */
        softreset();
        return;
      case 68:  /* F11: change disk in Drive 2 */
        if (icardok) {
          Timer1.stop();
          iselect = getdskfile(diskimage, 2);
          if (iselect != 0) {
            drivereinit2();
            driveload(&drivedisk2, diskimage);
          }
          if (disp_mode == 0) {
            graphics_mode(1);
          } else {
            text_mode();
          }
          Timer1.start();
        }
        return;
      case 67: /* F10: change disk in Drive 1 */
        if (icardok) {
          Timer1.stop();
          iselect = getdskfile(diskimage, 1);
          if (iselect != 0) {
            drivereinit1();
            driveload(&drivedisk1, diskimage);
          }
          if (disp_mode == 0) {
            graphics_mode(1);
          } else {
            text_mode();
          }
          Timer1.start();
        }
        return;
      case 66: /* F9: display emulation frequency */
        bFreqdisp=!bFreqdisp;
        return;
    } // end switch
  } // end special keys processing
}

////////////////////////////////////////////////////////////////////////
// the following commented lines were used to test the 6502 and
// the video scanner without the APPLE II ROM
// set jump vector to $0800
//  RAM[0xFFFC]=0x00; // low byte
//  RAM[0xFFFD]=0x08; // high byte
//  Serial.print(RAM[0xFFFD],HEX);Serial.println(RAM[0xFFFC],HEX);
// load this very simple 6502 program to $800
// it shows string ABC on the left top of the screen
// by directly writing to the video memory
// LDA #$41
// STA $0400
// LDA #$42
// STA $0401
// LDA #$43
// STA $0402
// there: JMP there
// hand assembled 6502 code
//  RAM[0x0800]=0xa9;
//  RAM[0x0800+0x01]=0x41; //A
//  RAM[0x0800+0x02]=0x8d;
//  RAM[0x0800+0x03]=0x00;
//  RAM[0x0800+0x04]=0x04;
//  RAM[0x0800+0x05]=0xa9;
//  RAM[0x0800+0x06]=0x42; //B
//  RAM[0x0800+0x07]=0x8d;
//  RAM[0x0800+0x08]=0x01;
//  RAM[0x0800+0x09]=0x04;
//  RAM[0x0800+0x0a]=0xa9;
//  RAM[0x0800+0x0b]=0x43; //C
//  RAM[0x0800+0x0c]=0x8d;
//  RAM[0x0800+0x0d]=0x02;
//  RAM[0x0800+0x0e]=0x04;
//  RAM[0x0800+0x0f]=0x4c;
//  RAM[0x0800+0x10]=0x0f;
//  RAM[0x0800+0x11]=0x08;
