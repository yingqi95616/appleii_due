// VIDEO SCANNER EMULATOR FOR THE APPLE II/II+
// WRITTEN BY: QI YING

// optimization options
//#pragma GCC push_options
//#pragma GCC optimize ("O3")
//#pragma GCC optimize ("unroll-loops")
//#pragma GCC optimize ("fast-math")
//#pragma GCC optimize ("lto")

extern uint8_t file_list(char *sfilelist[20]);
char dskfiles[20][13];
char *files[20];

// TFT touch screen
#include <UTFT.h>
UTFT myGLCD(HX8347I, 38, 39, 40, 41); // HX8347I is the controler model

// marcos for bitwise operations
#define BIT_FLIP(a,b) ((a) ^= (1ULL<<(b)))  // marco for flipping a bit
#define BIT_SET(a,b) ((a) |= (1ULL<<(b)))
#define BIT_CLEAR(a,b) ((a) &= ~(1ULL<<(b)))
#define BIT_CHECK(a,b) (!!((a) & (1ULL<<(b))))        // '!!' to make sure this returns 0 or 1


extern uint8_t AppleFont[];            /* 8x8 small font, 764 bytes */
#define TEXTFONT AppleFont

//#define MONOCOLOR

#ifdef MONOCOLOR
#define FONT_COLOR VGA_GREEN
#else
#define FONT_COLOR VGA_WHITE
#endif

#define font_x 7                      /* some font size related constants */
#define font_yd2 4
#define font_y 8
#define fonty8 64

// softswitch status
#define GRMODE 0                      /* graphics mode */
#define TXMODE 1                      /* text mode */
#define LORES 0                       /* low resolution */
#define HIRES 1                       /* high resolution */
#define GR_PAGE1 1                    /* page 1 */
#define GR_PAGE2 2                    /* page 2 */

// RAM address for different display modes
//      TOP/         MIDDLE/      BOTTOM/      (SCREEN HOLES)
//BASE  FIRST 40     SECOND 40    THIRD 40     UNUSED 8
//ADDR  #  RANGE     #  RANGE     #  RANGE     RANGE
//$400  00 $400-427  08 $428-44F  16 $450-477  $478-47F
//$480  01 $480-4A7  09 $4A8-4CF  17 $4D0-4F7  $4F8-4FF
//$500  02 $500-527  10 $528-54F  18 $550-577  $578-57F
//$580  03 $580-5A7  11 $5A8-5CF  19 $5D0-5F7  $5F8-5FF
//$600  04 $600-627  12 $628-64F  20 $650-677  $678-67F
//$680  05 $680-6A7  13 $6A8-6CF  21 $6D0-6F7  $6F8-6FF
//$700  06 $700-727  14 $728-74F  22 $750-777  $778-77F
//$780  07 $780-7A7  15 $7A8-7CF  23 $7D0-7F7  $7F8-7FF
// for a discussion/explaination of the screen holes, see
// https://retrocomputing.stackexchange.com/questions/2534/what-are-the-screen-holes-in-apple-ii-graphics
// the high resolution mode is 280*192 pixels in full screen
// each byte represents 7 continous pixels on a line, so each line needs 40 bytes.
// a total of 128 continous bytes (called a segment) is used to represent three screen lines (120 bytes)
// so there is a 8-byte "hole" at the end of each segment.
// In the original video scanner hardware, the three lines in the same segment are not continous on the
// screen. In fact, they are 64 lines apart. For example, the first segment represents line 0, 64, 128;
// the last segment (segment 63), represents line 63, 107 and 191.
// Since there are 64 segments, a total of 8*64=512 bytes is wasted.

#define T1_ADDR 0x400                 /* text mode page 1 */
#define T2_ADDR 0x800                 /* text mode page 2 */
#define H1_ADDR 0x2000                /* high resolution mode page 1 */
#define H2_ADDR 0x4000                /* high resolution mode page 2 */
#define VMSEGSIZE 0x80                /* 128 bytes video memory segments */

#define ALL_TEXT 0                    /* screen mode */
#define ALL_LORES 1
#define ALL_HIRES 2
#define MIX_LORTX 3
#define MIX_HIRTX 4

#define SCREEN_X_ORIG 20    // shift the origin of x on the screen

uint8_t screen_mode;                  /* screen mode */
uint16_t grstaddr;                    /* video ram address in main RAM */
uint8_t hrblock;
uint8_t scanline;
uint16_t vmblksegln;
uint8_t vmseg;                        /* current video ram segment (128-byte long) */
uint8_t vmpos;                        /* position in the current segment */
uint16_t screen_x;                    /* x location on screen */
uint16_t screen_y;                    /* y location on screen */
uint16_t vmsegpos;                    /* vmseg*VMSEGSIZE to save some calculation time */
uint8_t video_ram_hires[8 * 1024];          /* internal buffer for video RAM */
uint8_t video_ram_lores[1 * 1024];

// these variables are for displaying text in mixed high resolution mode
uint16_t grstaddr_mxtx;                    /* video ram address in main RAM */
uint8_t vmseg_mxtx;                        /* current video ram segment (128-byte long) */
uint8_t vmpos_mxtx;                        /* position in the current segment */
uint16_t screen_x_mxtx;                    /* x location on screen */
uint16_t screen_y_mxtx;                    /* y location on screen */
uint16_t vmsegpos_mxtx;                    /* vmseg*VMSEGSIZE to save some calculation time */

// variables related with display flashing characters
//https://groups.google.com/forum/#!topic/comp.sys.apple2/_AObBNrMkgA
//The blink rate of flashing text is not adjustable.
//In the Apple IIe and later, it is controlled by a counter clocked off
//the video scanner inside the IOU chip. It is a fixed rate which will be
//identical for every machine. According to "Understanding the Apple IIe"
//by Jim Sather, it is 1.87 Hz in the US IIe model. There is probably a
//small difference with the International IIe, since its video circuits
//are clocked at 14.25 MHz instead of 14.31818 MHz.
//
//In the Apple ][ and ][+, the flash timing is controlled by a simple
//analog delay circuit. I don't have a detailed schematic handy, but I
//expect it is an R-C delay circuit (resistor and capacitor). There will
//be a fair amount of variation between specific machines due to the
//margin of error in the resistor and capacity rating (potentially in the
//order of +/- 10% from optimum, depending on the rating of the components
//Apple used, and it may vary even more as the capacitors age).
#define FLASH_COUNT_INIT 5000        /* this can be adjusted to allow faster/slower flashing rate */
uint16_t flash_count;                 /* countdown counter to trigger a reverse
                                         of a flashing character */
uint8_t flash_mode;                   /* current flashing mode (0=normal; 1=reverse) */
uint8_t flash_status[128];            /* bits to indicator flashing status on each character on the screen*/

//https://mrob.com/pub/xapple2/colors.html
//..Original Apple ][ values...  ..........IIGS values..........
//                   -R- -G- -B-              12-bit  -R- -G- -B-
// black    COLOR=0    0   0   0  Black       $0000     0   0   0
// red      COLOR=1  227  30  96  Deep Red    $0D03   221   0  51
// dk blue  COLOR=2   96  78 189  Dark Blue   $0009     0   0 153
// purple   COLOR=3  255  68 253  Purple      $0D2D   221  34 221
// dk green COLOR=4    0 163  96  Dark Green  $0072     0 119  34
// gray     COLOR=5  156 156 156  Dark Gray   $0555    85  85  85
// med blue COLOR=6   20 207 253  Medium Blue $022F    34  34 255
// lt blue  COLOR=7  208 195 255  Light Blue  $06AF   102 170 255
// brown    COLOR=8   96 114   3  Brown       $0850   136  85   0
// orange   COLOR=9  255 106  60  Orange      $0F60   255 102   0
// grey     COLOR=10 156 156 156  Light Gray  $0AAA   170 170 170
// pink     COLOR=11 255 160 208  Pink        $0F98   255 153 136
// lt green COLOR=12  20 245  60  Light Green $01D0    17 221   0
// yellow   COLOR=13 208 221 141  Yellow      $0FF0   255 255   0
// aqua     COLOR=14 114 255 208  Aquamarine  $04F9    68 255 153
// white    COLOR=15 255 255 255  White       $0FFF   255 255 255
// RGB colors used in the LORES mode

#define COLOR_VIDEO
//#undef COLOR_VIDEO

#ifdef COLOR_VIDEO
uint8_t gr_color_rgb[16][3] = {  //standard APPLE II color
  0,  0,  0,        // black    COLOR=0
  227, 30, 96,      // red      COLOR=1
  96, 78, 189,      // dk blue  COLOR=2
  255, 68, 253,     // purple   COLOR=3
  0, 163, 96,       // dk green COLOR=4
  156, 156, 156,    // gray     COLOR=5
  20, 207, 253,     // med blue COLOR=6
  208, 195, 255,    // lt blue  COLOR=7
  96, 114,  3,      // brown    COLOR=8
  255, 106, 60,     // orange   COLOR=9
  156, 156, 156,    // grey     COLOR=10
  255, 160, 208,    // pink     COLOR=11
  20, 245, 60,      // lt green COLOR=12
  208, 221, 141,    // yellow   COLOR=13
  114, 255, 208,    // aqua     COLOR=14
  255, 255, 255     // white    COLOR=15
};
#else  // grey scale 
uint8_t gr_color_rgb[16][3] = {
  0,  0,  0,        // black    COLOR=0
  96, 96, 96,       // red      COLOR=1
  95, 95, 95,       // dk blue  COLOR=2
  144, 144, 144,    // purple   COLOR=3
  107, 107, 107,    // dk green COLOR=4
  156, 156, 156,    // gray     COLOR=5
  155, 155, 155,    // med blue COLOR=6
  205, 205, 205,    // lt blue  COLOR=7
  97, 97,  97,      // brown    COLOR=8
  146, 146, 146,    // orange   COLOR=9
  155, 155, 155,    // grey     COLOR=10
  194, 194, 194,    // pink     COLOR=11
  157, 157, 157,    // lt green COLOR=12
  208, 208, 208,    // yellow   COLOR=13
  207, 207, 207,    // aqua     COLOR=14
  255, 255, 255     // white    COLOR=15
};
#endif

word gr_color[16];  // combined RGB color

// color codes for the HIRES display mode
#define APPLEII_PURPLE 3
#define APPLEII_GREEN 12
#define APPLEII_BLUE 6
#define APPLEII_ORANGE 9
#define APPLEII_BLACK 0

void video_scanner() {
  /* main function of the video scanner */

  flash_count--;                     /* decrease flash counter */
  if (flash_count == 0)  {           /* flip the flash mode with it goes to zero */
    flash_mode = 1 - flash_mode;
    flash_count = FLASH_COUNT_INIT;
  }
  switch (screen_mode) {             /* call scanners based on screen mode */
    case ALL_TEXT:
      video_scanner_text();
      return;
    case ALL_HIRES:
      video_scanner_hgr();
      return;
    case MIX_HIRTX:
      video_scanner_mixhgr();
      video_scanner_mxtx();
      return;
    case MIX_LORTX:
      video_scanner_mixgr();
      return;
    case ALL_LORES:
      video_scanner_gr();
      return;
  }
}

#ifndef MONOCOLOR
inline void plot_hgr_byte(uint8_t c1)
/* display one byte of pixels in HIRES mode */
{
  const word color_code[2][2] = {
    APPLEII_PURPLE, APPLEII_GREEN,
    APPLEII_BLUE, APPLEII_ORANGE,
  };
  uint8_t color_select;     /* color modes (P/G or B/O) */
  uint8_t icolor;       /* display color index */
  uint8_t sel;          /* even/odd bit tracker */

  if (screen_x % 2) // first bit is a odd column
    sel = 1;
  else
    sel = 0;

  //color_select = (uint8_t)(c1 & (1u << 7)); // bit 7 is the color selection bit (1=on, 0=off)
  if ((uint8_t)(c1 & (1u << 7)))
    color_select = 1;
  else
    color_select = 0;

  myGLCD.pinCS = LOW;
  myGLCD.setXY(SCREEN_X_ORIG + screen_x, screen_y,
               SCREEN_X_ORIG + screen_x + 6, screen_y);
  for ( int i = 6; i >= 0; i--) {
    if ((uint8_t)(c1 & (1u << i))) {
      icolor = color_code[color_select][sel];
      myGLCD.setPixel(gr_color[icolor]);
    } else {
      myGLCD.setPixel(gr_color[0]);
    }
    BIT_FLIP(sel, 0);
  }
  myGLCD.pinCS = HIGH;
}
#else
inline void plot_hgr_byte(uint8_t c1)
/* display one byte of pixels in HIRES mode */
{
  myGLCD.pinCS = LOW;

  myGLCD.setXY(SCREEN_X_ORIG + screen_x, screen_y,
               SCREEN_X_ORIG + screen_x + 6, screen_y);

  for ( int i = 6; i >= 0; i--) {
    if (c1 & (1u << i)) {
      //      myGLCD.setColor(FONT_COLOR);
      //      myGLCD.drawPixel(SCREEN_X_ORIG + screen_x + i, screen_y);
      myGLCD.setPixel(FONT_COLOR);
    } else {
      myGLCD.setPixel(gr_color[0]);
      //myGLCD.setColor(0, 0, 0);
      //myGLCD.drawPixel(SCREEN_X_ORIG + screen_x + i, screen_y);
    }
  }
  myGLCD.pinCS = HIGH;
}
#endif

inline void plot_text_byte(uint8_t c1, uint16_t ipos, uint8_t *video_ram,
                           uint16_t screen_x, uint16_t screen_y)
{
  // only redraw when the RAM is updated
  if (c1 != *video_ram) {
    *video_ram = c1;
    if (c1 >= 0xA0) {      // normal characters
      myGLCD.setColor(FONT_COLOR);
      myGLCD.setBackColor(VGA_BLACK);
      c1 &= 0x7f;  // -128
    } else if (c1 < 0x40) { // inverse characters
      myGLCD.setColor(VGA_BLACK);
      myGLCD.setBackColor(FONT_COLOR);
      if (c1 < 0x20)
        c1 = c1 + 0x40; // + 64
    } else if (c1 >= 0x40 && c1 < 0x80) { // flash characters
      if (c1 > 0x5f) c1 = c1 - 0x40;
      //int np = ipos / 8;
      uint8_t np = (uint8_t)(ipos >> 3);
      uint8_t nbit = ipos - (uint8_t)(np << 3);
      if (flash_mode == 1) {
        BIT_SET(flash_status[np], nbit);
        myGLCD.setColor(VGA_BLACK);
        myGLCD.setBackColor(FONT_COLOR);
      } else {
        BIT_CLEAR(flash_status[np], nbit);
        myGLCD.setColor(FONT_COLOR);
        myGLCD.setBackColor(VGA_BLACK);
      }
    }
    myGLCD.printChar(c1, SCREEN_X_ORIG + screen_x, screen_y);
  } else if (c1 >= 0x40 && c1 < 0x80) { // flashing mode characters
    if (c1 > 0x5f) c1 -= 0x40;
    uint8_t np = (uint8_t)(ipos >> 3);
    uint8_t nbit = ipos - (uint8_t)(np << 3);
    if (flash_mode == 1 && BIT_CHECK(flash_status[np], nbit) == 0) {
      myGLCD.setColor(VGA_BLACK);
      myGLCD.setBackColor(FONT_COLOR);
      BIT_SET(flash_status[np], nbit);
      myGLCD.printChar(c1, SCREEN_X_ORIG + screen_x, screen_y);
    } else if (flash_mode == 0 && BIT_CHECK(flash_status[np], nbit) == 1) {
      myGLCD.setColor(FONT_COLOR);
      myGLCD.setBackColor(VGA_BLACK);
      BIT_CLEAR(flash_status[np], nbit);
      myGLCD.printChar(c1, SCREEN_X_ORIG + screen_x, screen_y);
    }
  }
}

void video_scanner_hgr()
/* 8 blocks, each block has 8 segments, each segment has 3 lines */
{
  uint8_t c2;
  uint16_t ipos;
  //myGLCD.pinCS=LOW;
  for (int i = 0; i < 8; i++) {  // scan 8 bytes a time (56 pixels)
    ipos = vmblksegln + vmpos++;
    videobyte = RAM[grstaddr + ipos];
    c2 = video_ram_hires[ipos];
    if (videobyte != c2) {
      //mask = c1 ^ c2;
      plot_hgr_byte(videobyte);
      video_ram_hires[ipos] = videobyte;
    }
    screen_x += 7;
    if (vmpos > 0x27) {
      scanline++;
      vmblksegln += 0x28;
      vmpos = 0;
      screen_x = 0;
      screen_y += 64;
      if (scanline > 2) {
        vmseg++;
        scanline = 0;
        vmblksegln = hrblock * 0x400 + vmseg * 0x80;
        screen_y = hrblock + vmseg * 8;
        if (vmseg > 7) {
          hrblock++;
          vmseg = 0;
          vmblksegln = hrblock * 0x400;
          screen_y = hrblock;
          if (hrblock > 7) {
            hrblock = 0;
            screen_y = 0;
            vmblksegln = 0;
          }
        }
      }
    }
  }
  //myGLCD.pinCS=HIGH;
}

void video_scanner_mixhgr()
{
  uint8_t c2;
  uint16_t ipos;
  //myGLCD.pinCS=LOW;
  for (int i = 0; i < 8; i++) {
    if (screen_y < 160) {
      ipos = vmblksegln + vmpos++;
      videobyte = RAM[grstaddr + ipos];
      c2 = video_ram_hires[ipos];
      if (videobyte != c2) {
        //        mask=c1 ^ c2;
        plot_hgr_byte(videobyte);
        video_ram_hires[ipos] = videobyte;
      }
      screen_x += 7;
    } else {
      vmpos = vmpos + 0x28; // skip an entire line
    }

    if (vmpos > 0x27) {
      scanline++;
      vmblksegln += 0x28;
      vmpos = 0;
      screen_x = 0;
      screen_y += 64;
      if (scanline > 2) {
        vmseg++;
        scanline = 0;
        vmblksegln = hrblock * 0x400 + vmseg * 0x80;
        screen_y = hrblock + vmseg * 8;
        if (vmseg > 7) {
          hrblock++;
          vmseg = 0;
          vmblksegln = hrblock * 0x400;
          screen_y = hrblock;
          if (hrblock > 7) {
            hrblock = 0;
            screen_y = 0;
            vmblksegln = 0;
          }
        }
      }
    }
  }
  //myGLCD.pinCS=HIGH;
}

inline void video_scanner_mixgr()
{
  uint16_t ipos;
  uint8_t c2;

  ipos = vmsegpos + vmpos++;
  videobyte = RAM[grstaddr + ipos];

  // this is the LORES part
  if (screen_y < font_y * 20) {
    c2 = video_ram_lores[ipos];
    if (videobyte != c2) {
      //      if ( (c1 & 0x0F) != (c2 & 0x0F) ) {
      //        myGLCD.setColor(gr_color_rgb[c1 & 0x0F][0],
      //                        gr_color_rgb[c1 & 0x0F][1],
      //                        gr_color_rgb[c1 & 0x0F][2]);
      myGLCD.setColor(gr_color[videobyte & 0x0F]);
      myGLCD.fillRect(SCREEN_X_ORIG + screen_x, screen_y,
                      SCREEN_X_ORIG + screen_x + font_x - 1, screen_y + font_yd2 - 1);
      //      }
      //      if ((c1 >> 4) != (c2 >> 4)) {
      //        myGLCD.setColor(gr_color_rgb[(uint8_t)(c1 >> 4)][0],
      //                      gr_color_rgb[(uint8_t)(c1 >> 4)][1],
      //                      gr_color_rgb[(uint8_t)(c1 >> 4)][2]);
      myGLCD.setColor(gr_color[videobyte >> 4]);
      myGLCD.fillRect(SCREEN_X_ORIG + screen_x, screen_y + font_yd2,
                      SCREEN_X_ORIG + screen_x + font_x - 1, screen_y + font_y - 1);
      //      }
      video_ram_lores[ipos] = videobyte;
    }
    // this is the text part
  } else {
    plot_text_byte(videobyte, ipos, &video_ram_lores[ipos], screen_x, screen_y);
  }
  screen_x += font_x;
  if (vmpos == 0x28 || vmpos == 0x50) {
    screen_x = 0;
    screen_y += fonty8;
  } else if (vmpos == 0x78 && vmseg < 7) {
    vmseg++;
    vmpos = 0;
    vmsegpos += VMSEGSIZE;
    screen_x = 0;
    screen_y = vmseg * font_y;
  } else if (vmpos == 0x78 && vmseg == 7) {
    vmseg = 0;
    vmpos = 0;
    vmsegpos = 0;
    screen_x = 0;
    screen_y = 0;
  }
}

void video_scanner_gr()
{
  uint16_t ipos;
  uint8_t c2;

  ipos = vmsegpos + vmpos++;
  videobyte = RAM[grstaddr + ipos];
  c2 = video_ram_lores[ipos];
  if (videobyte != c2) {
    //    if ( (c1 & 0x0F) != (c2 & 0x0F) ) {
    myGLCD.setColor(gr_color[videobyte & 0x0F]);
    myGLCD.fillRect(SCREEN_X_ORIG + screen_x, screen_y,
                    SCREEN_X_ORIG + screen_x + font_x - 1, screen_y + font_yd2 - 1);
    //    }
    //    if ((c1 >> 4) != (c2 >> 4)) {
    myGLCD.setColor(gr_color[videobyte >> 4]);
    myGLCD.fillRect(SCREEN_X_ORIG + screen_x, screen_y + font_yd2,
                    SCREEN_X_ORIG + screen_x + font_x - 1, screen_y + font_y - 1);
    //    }
    video_ram_lores[ipos] = videobyte;
  }
  screen_x += font_x;
  if (vmpos == 0x28 || vmpos == 0x50) {
    screen_x = 0;
    screen_y += fonty8;
  } else if (vmpos == 0x78 && vmseg < 7) {
    vmseg++;
    vmpos = 0;
    vmsegpos += VMSEGSIZE;
    screen_x = 0;
    screen_y = vmseg * font_y;
  } else if (vmpos == 0x78 && vmseg == 7) {
    vmseg = 0;
    vmpos = 0;
    vmsegpos = 0;
    screen_x = 0;
    screen_y = 0;
  }
}

inline void video_scanner_text()
{
  uint16_t ipos;
  //uint8_t c1;

  ipos = vmsegpos + vmpos++;
  videobyte = RAM[grstaddr + ipos];
  plot_text_byte(videobyte, ipos, &video_ram_lores[ipos], screen_x, screen_y);

  screen_x += font_x;
  if (vmpos == 0x28 || vmpos == 0x50) {
    screen_x = 0;
    screen_y += fonty8;
  } else if (vmpos == 0x78 && vmseg < 7) {
    vmseg++;
    vmpos = 0;
    vmsegpos += VMSEGSIZE;
    screen_x = 0;
    screen_y = vmseg * font_y;
  } else if (vmpos == 0x78 && vmseg == 7) {
    vmseg = 0;
    vmpos = 0;
    vmsegpos = 0;
    screen_x = 0;
    screen_y = 0;
  }

}

inline void video_scanner_mxtx()
{
  uint16_t ipos;
  //uint8_t c1;

  ipos = vmsegpos_mxtx + vmpos_mxtx++;

  if (screen_y_mxtx > 159) {
    videobyte = RAM[grstaddr_mxtx + ipos];
    plot_text_byte(videobyte, ipos, &video_ram_lores[ipos], screen_x_mxtx, screen_y_mxtx);
  }
  screen_x_mxtx += font_x;
  if (vmpos_mxtx == 0x28 || vmpos_mxtx == 0x50) {
    screen_x_mxtx = 0;
    screen_y_mxtx += fonty8;
  } else if (vmpos_mxtx == 0x78 && vmseg_mxtx < 7) {
    vmseg_mxtx++;
    vmpos_mxtx = 0;
    vmsegpos_mxtx += VMSEGSIZE;
    screen_x_mxtx = 0;
    screen_y_mxtx = vmseg_mxtx * font_y;
  } else if (vmpos_mxtx == 0x78 && vmseg_mxtx == 7) {
    vmseg_mxtx = 4;
    vmpos_mxtx = 0;
    vmsegpos_mxtx = 4 * VMSEGSIZE;
    screen_x_mxtx = 0;
    screen_y_mxtx = 4 * font_y;
    //    vmseg_mxtx = 0;
    //    vmpos_mxtx = 0;
    //    vmsegpos_mxtx = 0;
    //    screen_x_mxtx = 0;
    //    screen_y_mxtx = 0;
  }
}

void text_mode()
{

  if (igrpg == GR_PAGE1 ) {
    grstaddr = T1_ADDR;
  } else {
    grstaddr = T2_ADDR;
  }
  vmseg = 0;  // first segment
  vmpos = 0;  // first position
  vmsegpos = 0;
  screen_x = 0;
  screen_y = 0;
  screen_mode = ALL_TEXT;

  //  if (disp_mode != disp_mode_old) {
  myGLCD.clrScr();
  disp_mode_old = disp_mode;
  for (int i = 0; i < 1024; i++) video_ram_lores[i] = RAM[grstaddr + i] + 1;
  //  }
  myGLCD.setColor(FONT_COLOR);
}

void graphics_mode(int ihow)
{
  // determine the current display mode first
  if (bHIRES == 0) {
    if (mixed_mode == 1)
      screen_mode = MIX_LORTX;
    else
      screen_mode = ALL_LORES;
  } else {
    if (mixed_mode == 1) {    // mixed mode
      screen_mode = MIX_HIRTX;
      if (igrpg == GR_PAGE1)
        grstaddr_mxtx = T1_ADDR;
      else
        grstaddr_mxtx = T2_ADDR;
    } else
      screen_mode = ALL_HIRES;
  }
      if (screen_mode == MIX_LORTX || screen_mode == ALL_LORES) {
        if (igrpg == GR_PAGE1)
          grstaddr = T1_ADDR;
        else
          grstaddr = T2_ADDR;
      } else {
        if (igrpg == GR_PAGE1) {
          grstaddr = H1_ADDR;
          if (screen_mode == MIX_HIRTX) grstaddr_mxtx = T1_ADDR;
        } else {
          grstaddr = H2_ADDR;
          if (screen_mode == MIX_HIRTX) grstaddr_mxtx = T2_ADDR;
        }
      }
      
  switch (ihow) {
    case 1:     // enter graphics from text mode
      myGLCD.clrScr();
      if (igrpg == GR_PAGE1 ) {
        memcpy(&video_ram_lores, &RAM[T1_ADDR], 1024 * sizeof(uint8_t));
        for (int i = 0; i < 1024; i++) video_ram_lores[i] += 1;
        memcpy(&video_ram_hires, &RAM[H1_ADDR], 8192 * sizeof(uint8_t));
        for (int i = 0; i < 8192; i++) video_ram_hires[i] += 1;
      } else {
        memcpy(&video_ram_lores, &RAM[T2_ADDR], 1024 * sizeof(uint8_t));
        for (int i = 0; i < 1024; i++) video_ram_lores[i] += 1;
        memcpy(&video_ram_hires, &RAM[H2_ADDR], 8192 * sizeof(uint8_t));
        for (int i = 0; i < 8192; i++) video_ram_hires[i] += 1;
      }
      
      vmseg = 0;  // first segment
      vmpos = 0;  // first position
      vmsegpos = 0;
      screen_x = 0;
      screen_y = 0;
      hrblock = 0;
      scanline = 0;
      vmblksegln = 0;
      break;
    case 2:
      if (screen_mode == MIX_LORTX || screen_mode == ALL_LORES) {  // low resolution graphics
        memcpy(&video_ram_lores, &RAM[grstaddr], 1024 * sizeof(uint8_t));
        for (int i = 0; i < 1024; i++) video_ram_lores[i] += 1;
      } else  { // high resolution graphics
        memcpy(&video_ram_hires, &RAM[grstaddr], 8192 * sizeof(uint8_t));
        for (int i = 0; i < 8192; i++) video_ram_hires[i] += 1;
      }
      break;
    case 3:   // mixed mode -> on
      if (screen_mode == MIX_LORTX || screen_mode == ALL_LORES) {  // low resolution graphics
        memcpy(&video_ram_lores, &RAM[grstaddr], 1024 * sizeof(uint8_t));
        for (int i = 0; i < 1024; i++) video_ram_lores[i] += 1;
      } else {  // high resolution graphics
        memcpy(&video_ram_hires, &RAM[grstaddr], 8192 * sizeof(uint8_t));
        for (int i = 0; i < 8192; i++) video_ram_hires[i] += 1;
        memcpy(&video_ram_lores, &RAM[grstaddr_mxtx], 1024 * sizeof(uint8_t));
        for (int i = 0; i < 1024; i++) video_ram_lores[i] += 1;
        vmseg_mxtx = 4;
        vmpos_mxtx = 0;
        vmsegpos_mxtx = 4 * VMSEGSIZE;
        screen_x_mxtx = 0;
        screen_y_mxtx = 4 * font_y;
      }
      break;
    case 4:   // page 1/2 switch
      if (screen_mode == MIX_LORTX || screen_mode == ALL_LORES) {
        if (igrpg == GR_PAGE1)
          grstaddr = T1_ADDR;
        else
          grstaddr = T2_ADDR;
      } else {
        if (igrpg == GR_PAGE1) {
          grstaddr = H1_ADDR;
          if (screen_mode == MIX_HIRTX) grstaddr_mxtx = T1_ADDR;
        } else {
          grstaddr = H2_ADDR;
          if (screen_mode == MIX_HIRTX) grstaddr_mxtx = T2_ADDR;
        }
      }
      break;
    case 5:   // high res off
      memcpy(&video_ram_lores, &RAM[grstaddr], 1024 * sizeof(uint8_t));
      for (int i = 0; i < 1024; i++) video_ram_lores[i] += 1;
      vmseg = 0;  // first segment
      vmpos = 0;  // first position
      vmsegpos = 0;
      screen_x = 0;
      screen_y = 0;
      hrblock = 0;
      scanline = 0;
      vmblksegln = 0;
      break;
    case 6:   // high res on
      //Serial.print("page:");
      //Serial.println(igrpg);
      //Serial.print("Mode:");
      //Serial.println(screen_mode);
      if (igrpg == GR_PAGE1)
        memcpy(&video_ram_hires, &RAM[H1_ADDR], 8192 * sizeof(uint8_t));
      else
        memcpy(&video_ram_hires, &RAM[H2_ADDR], 8192 * sizeof(uint8_t));
      for (int i = 0; i < 8192; i++) video_ram_hires[i] += 1;
      if (screen_mode == MIX_HIRTX) {
        memcpy(&video_ram_lores, &RAM[grstaddr_mxtx], 1024 * sizeof(uint8_t));
        for (int i = 0; i < 1024; i++) video_ram_lores[i] += 1;
        vmseg_mxtx = 4;
        vmpos_mxtx = 0;
        vmsegpos_mxtx = 4 * VMSEGSIZE;
        screen_x_mxtx = 0;
        screen_y_mxtx = 4 * font_y;
      }
      vmseg = 0;  // first segment
      vmpos = 0;  // first position
      vmsegpos = 0;
      screen_x = 0;
      screen_y = 0;
      hrblock = 0;
      scanline = 0;
      vmblksegln = 0;
      break;
  }

}

void graphics_mode()
{
  if (bHIRES == 0) {        // low resolution graphics mode
    if (igrpg == GR_PAGE1)
      grstaddr = T1_ADDR;
    else
      grstaddr = T2_ADDR;

    if (mixed_mode == 1) {
      screen_mode = MIX_LORTX;
      memcpy(&video_ram_lores, &RAM[grstaddr], 1024 * sizeof(uint8_t));
      for (int i = 0; i < 1024; i++) video_ram_lores[i] += 1;
    } else {
      screen_mode = ALL_LORES;
      memcpy(&video_ram_lores, &RAM[grstaddr], 1024 * sizeof(uint8_t));
      for (int i = 0; i < 1024; i++) video_ram_lores[i] += 1;
    }

  } else {                // high resolution graphics mode
    if (igrpg == GR_PAGE1) {
      grstaddr = H1_ADDR;
    } else {
      grstaddr = H2_ADDR;
    }

    if (mixed_mode == 1) {    // mixed mode
      screen_mode = MIX_HIRTX;
      if (igrpg == GR_PAGE1)
        grstaddr_mxtx = T1_ADDR;
      else
        grstaddr_mxtx = T2_ADDR;
      vmseg_mxtx = 4;
      vmpos_mxtx = 0;
      vmsegpos_mxtx = 4 * VMSEGSIZE;
      screen_x_mxtx = 0;
      screen_y_mxtx = 4 * font_y;
      memcpy(&video_ram_lores, &RAM[grstaddr_mxtx], 1024 * sizeof(uint8_t));
      for (int i = 0; i < 1024; i++) video_ram_lores[i] += 1;

    } else {                // full screen mode
      if (screen_mode == MIX_HIRTX) {   // needs to erase the text part if switching from mixed screen
        myGLCD.clrScr();
        //for (int i = 0; i < 8192; i++) if (video_ram_hires[i] != 0) video_ram_hires[i] += 1;
        if (igrpg == GR_PAGE1)
          for (int i = 0; i < 8192; i++) video_ram_hires[i] = RAM[H1_ADDR + i] + 1;
        else
          for (int i = 0; i < 8192; i++) video_ram_hires[i] = RAM[H2_ADDR + i] + 1;
      }
      screen_mode = ALL_HIRES;
    }
  }

  if (disp_mode != disp_mode_old) {
    myGLCD.clrScr();
    disp_mode_old = disp_mode;
    if (igrpg == GR_PAGE1) {
      for (int i = 0; i < 8192; i++) video_ram_hires[i] = RAM[H1_ADDR + i] + 1;
      for (int i = 0; i < 1024; i++) video_ram_lores[i] = RAM[T1_ADDR + i] + 1;
    } else {
      for (int i = 0; i < 8192; i++) video_ram_hires[i] = RAM[H2_ADDR + i] + 1;
      for (int i = 0; i < 1024; i++) video_ram_lores[i] = RAM[T2_ADDR + i] + 1;
    }
  }

  vmseg = 0;  // first segment
  vmpos = 0;  // first position
  vmsegpos = 0;
  screen_x = 0;
  screen_y = 0;
  hrblock = 0;
  scanline = 0;
  vmblksegln = 0;
}

void reset_graphics()
{
  byte fch, fcl;
  /* start TFT screen */
  myGLCD.InitLCD(LANDSCAPE);
  myGLCD.setFont(AppleFont);
  myGLCD.setColor(FONT_COLOR);
  myGLCD.setBackColor(VGA_BLACK);
  myGLCD.clrScr();

  for (int i = 0; i < 16; i++) {
    fch = ((gr_color_rgb[i][0] & 248) | gr_color_rgb[i][1] >> 5);
    fcl = ((gr_color_rgb[i][1] & 28) << 3 | gr_color_rgb[i][2] >> 3);
    gr_color[i] = (fch << 8) | fcl;
  }

  igrpg = GR_PAGE1;
  igrpg_old = GR_PAGE1;
  disp_mode = TXMODE;
  disp_mode_old = TXMODE;
  screen_mode = ALL_TEXT;
  text_mode();  /* text mode, page 1 */
  clear_text(GR_PAGE1);
  memset(video_ram_hires, 0, sizeof(uint8_t) * 8192); /* clear video_ram buffer */
  memset(video_ram_lores, 0xA0, sizeof(uint8_t) * 1024); /* clear video_ram buffer */
  flash_count = 10000;
  flash_mode = 0;
  for (int i = 0; i < 128; i++)
    flash_status[i] = 0;
}

void clear_text(uint8_t page) {
  uint8_t *p;
  if (page == GR_PAGE1) {
    p = &RAM[T1_ADDR];
    //  Serial.print("Cleaning page from: ");
    //  Serial.println(T1_ADDR,HEX);
  } else if (page == GR_PAGE2) {
    p = &RAM[T2_ADDR];
    //   Serial.print("Cleaning page from: ");
    //  Serial.println(T1_ADDR,HEX);
  }

  // avoid deleting information in the "holes"
  for (int i = 0; i < 8; i++) {
    memset(p + 128 * i, 0xA0, sizeof(uint8_t) * 120);
  }
}

void show_cpu_freq(float a)
{
  word c, b;
  Timer1.stop(); // stop video scanning temporary
  c = myGLCD.getColor();
  b = myGLCD.getBackColor();
  myGLCD.setColor(FONT_COLOR);
  myGLCD.setBackColor(VGA_BLACK);
  myGLCD.printNumF(a , 1, 1, 200);
  if (a < 1000) myGLCD.printChar(' ', 41, 200);
  myGLCD.setColor(c);
  myGLCD.setBackColor(b);
  Timer1.start(); // resume video scanning
}

//void show_regs(uint16_t pc, uint8_t sp, uint8_t a, uint8_t x, uint8_t y, uint8_t cpustatus)
//{
//  char pc_s[5];
//  char sp_s[3];
//  char a_s[3];
//  char x_s[3];
//  char y_s[3];
//  char cpu_s[8];
//  word c, b;
//
//  Timer1.stop(); // stop video scanning temporary
//  c = myGLCD.getColor();
//  b = myGLCD.getBackColor();
//  myGLCD.setColor(VGA_WHITE);
//  myGLCD.setBackColor(VGA_BLACK);
//  itoa(pc, pc_s, 16); pc_s[4] = '\0';
//  itoa(sp, sp_s, 16); sp_s[2] = '\0';
//  itoa(a, a_s, 16); a_s[2] = '\0';
//  itoa(x, x_s, 16); x_s[2] = '\0';
//  itoa(y, y_s, 16); y_s[2] = '\0';
//  itoa(cpustatus, cpu_s, 2); sp_s[8] = '\0';
//
//  myGLCD.print(strupr(pc_s) , 0, 208);
//  myGLCD.print(strupr(sp_s), 0 + 5 * 8, 208);
//  myGLCD.print(strupr(a_s), 0 + 8 * 8, 208);
//  myGLCD.print(strupr(x_s), 0 + 11 * 8, 208);
//  myGLCD.print(strupr(y_s), 0 + 14 * 8, 208);
//  myGLCD.print(strupr(sp_s), 0 + 17 * 8, 208);
//  myGLCD.setColor(c);
//  myGLCD.setBackColor(b);
//  Timer1.start(); // resume video scanning
//}

uint8_t getdskfile(char *file, int disknumber)
//uint8_t select_file(char *file)
{
  int nfiles, iselect;
  for (int i = 0; i < 20; i++) files[i] = &dskfiles[i][0];
  nfiles = file_list(files);
  myGLCD.clrScr();
  myGLCD.setColor(FONT_COLOR);
  myGLCD.setBackColor(VGA_BLACK);
  myGLCD.print(F("CHOOSE AN IMAGE FOR DISK"), 0, 0);
  myGLCD.printNumI(disknumber, 168, 0);
  myGLCD.print(F(". [ESC]=SKIP"), 175, 0);
  iselect = 0;

aa: for (int i = 0; i < nfiles; i++) {
    if (i != iselect) {
      myGLCD.setColor(FONT_COLOR);
      myGLCD.setBackColor(VGA_BLACK);
      myGLCD.printNumI(i + 1, 0, 8 * (i + 1), 2);
      myGLCD.print(&dskfiles[i][0], 24, 8 * (i + 1));
    } else {
      myGLCD.setColor(VGA_BLACK);
      myGLCD.setBackColor(FONT_COLOR);
      myGLCD.printNumI(i + 1, 0, 8 * (i + 1), 2);
      myGLCD.print(&dskfiles[i][0], 24, 8 * (i + 1));
    }
  }
  curkey = 0;
  
  while (curkey == 0) {
    usb.Task();  
  }
  if (curkey == 0x88) iselect -= 1;
  if (curkey == 0x95) iselect += 1;
  if (iselect < 0) iselect = nfiles - 1;
  if (iselect > nfiles - 1) iselect = 0;
  //Serial.println(curkey, HEX);
  if (curkey != 0x8D && curkey != 0x9B ) goto aa;
  if (curkey == 0x8D) {
    strcpy(file, &dskfiles[iselect][0]);
    myGLCD.setColor(FONT_COLOR);
    myGLCD.setBackColor(VGA_BLACK);
    myGLCD.print(F("CONVERTING DISK IMAGE, PLEASE WAIT..."), 0, 168);
    //Serial.println("File selected:");
    //Serial.println(file);
    return iselect + 1;
  } else {
    //Serial.println("No file chosen");
    return 0;
  }
}
