#pragma GCC push_options
#pragma GCC optimize ("O3")
#pragma GCC optimize ("unroll-loops")
#pragma GCC optimize ("fast-math")
#pragma GCC optimize ("lto")
#include <SPI.h>
#include "disk.h"
//#include "SdFat.h"

#if SD_SPI_CONFIGURATION >= 3  // Must be set in SdFat/SdFatConfig.h
// Pin numbers in templates must be constants.
const uint8_t SOFT_MISO_PIN = 50;
const uint8_t SOFT_MOSI_PIN = 51;
const uint8_t SOFT_SCK_PIN  = 52;
// Chip select may be constant or RAM variable.
const uint8_t SD_CHIP_SELECT_PIN = 53;
const uint8_t chipSelect = 53;

SdFatSoftSpi<SOFT_MISO_PIN, SOFT_MOSI_PIN, SOFT_SCK_PIN> SD;
SdFile dataFile, sfile;

#else  // SD_SPI_CONFIGURATION >= 3
#error SD_SPI_CONFIGURATION must be set to 3 in SdFat/SdFatConfig.h
#endif  //SD_SPI_CONFIGURATION >= 3


void driveempty(drivedisk *disk);
void driveconvertsecnib(drivedisk *disk, uint8_t disk_volume); 
uint8_t drivewritesector(drivedisk *disk, uint8_t track, uint8_t sector);
uint8_t drivesave(drivedisk *disk);
uint8_t driveload(drivedisk *disk, char *filename);

drivedisk drivedisk1;
drivedisk drivedisk2;
uint8_t drivelatch; 
uint8_t drivelatch0ee;
uint8_t drivemotorflag1;
uint8_t drivemotorflag2;
uint8_t driveselect;

uint32_t trackpointer;
uint32_t bytecounter;
uint8_t errorcounter;

  uint8_t diskzap[256];
  uint8_t diskhap[256];

const uint8_t DISKIIROM[256] PROGMEM = {
  0xA2, 0x20, 0xA0, 0x00, 0xA2, 0x03, 0x86, 0x3C, 0x8A, 0x0A, 0x24, 0x3C,
  0xF0, 0x10, 0x05, 0x3C, 0x49, 0xFF, 0x29, 0x7E, 0xB0, 0x08, 0x4A, 0xD0,
  0xFB, 0x98, 0x9D, 0x56, 0x03, 0xC8, 0xE8, 0x10, 0xE5, 0x20, 0x58, 0xFF,
  0xBA, 0xBD, 0x00, 0x01, 0x0A, 0x0A, 0x0A, 0x0A, 0x85, 0x2B, 0xAA, 0xBD,
  0x8E, 0xC0, 0xBD, 0x8C, 0xC0, 0xBD, 0x8A, 0xC0, 0xBD, 0x89, 0xC0, 0xA0,
  0x50, 0xBD, 0x80, 0xC0, 0x98, 0x29, 0x03, 0x0A, 0x05, 0x2B, 0xAA, 0xBD,
  0x81, 0xC0, 0xA9, 0x56, 0x20, 0xA8, 0xFC, 0x88, 0x10, 0xEB, 0x85, 0x26,
  0x85, 0x3D, 0x85, 0x41, 0xA9, 0x08, 0x85, 0x27, 0x18, 0x08, 0xBD, 0x8C,
  0xC0, 0x10, 0xFB, 0x49, 0xD5, 0xD0, 0xF7, 0xBD, 0x8C, 0xC0, 0x10, 0xFB,
  0xC9, 0xAA, 0xD0, 0xF3, 0xEA, 0xBD, 0x8C, 0xC0, 0x10, 0xFB, 0xC9, 0x96,
  0xF0, 0x09, 0x28, 0x90, 0xDF, 0x49, 0xAD, 0xF0, 0x25, 0xD0, 0xD9, 0xA0,
  0x03, 0x85, 0x40, 0xBD, 0x8C, 0xC0, 0x10, 0xFB, 0x2A, 0x85, 0x3C, 0xBD,
  0x8C, 0xC0, 0x10, 0xFB, 0x25, 0x3C, 0x88, 0xD0, 0xEC, 0x28, 0xC5, 0x3D,
  0xD0, 0xBE, 0xA5, 0x40, 0xC5, 0x41, 0xD0, 0xB8, 0xB0, 0xB7, 0xA0, 0x56,
  0x84, 0x3C, 0xBC, 0x8C, 0xC0, 0x10, 0xFB, 0x59, 0xD6, 0x02, 0xA4, 0x3C,
  0x88, 0x99, 0x00, 0x03, 0xD0, 0xEE, 0x84, 0x3C, 0xBC, 0x8C, 0xC0, 0x10,
  0xFB, 0x59, 0xD6, 0x02, 0xA4, 0x3C, 0x91, 0x26, 0xC8, 0xD0, 0xEF, 0xBC,
  0x8C, 0xC0, 0x10, 0xFB, 0x59, 0xD6, 0x02, 0xD0, 0x87, 0xA0, 0x00, 0xA2,
  0x56, 0xCA, 0x30, 0xFB, 0xB1, 0x26, 0x5E, 0x00, 0x03, 0x2A, 0x5E, 0x00,
  0x03, 0x2A, 0x91, 0x26, 0xC8, 0xD0, 0xEE, 0xE6, 0x27, 0xE6, 0x3D, 0xA5,
  0x3D, 0xCD, 0x00, 0x08, 0xA6, 0x2B, 0x90, 0xDB, 0x4C, 0x01, 0x08, 0x00,
  0x00, 0x00, 0x00, 0x00
};

// used in converting nibbles
// dos3.3 sector to physical sector mapping
// dos sector 0x0d --> physical sector 0x01, etc.
const uint8_t dospos [] PROGMEM = {
  0x00, 0x0d, 0x0b, 0x09, 0x07, 0x05, 0x03, 0x01,
  0x0e, 0x0c, 0x0a, 0x08, 0x06, 0x04, 0x02, 0x0f
};
// prodos sector to physical sector mapping
const uint8_t prodospos [] PROGMEM = {
  0x00, 0x02, 0x04, 0x06, 0x08, 0x0a, 0x0c, 0x0e,
  0x01, 0x03, 0x05, 0x07, 0x09, 0x0b, 0x0d, 0x0f
};
const uint8_t diskwit [] PROGMEM = {
  0x96, 0x97, 0x9a, 0x9b, 0x9d, 0x9e, 0x9f, 0xa6,
  0xa7, 0xab, 0xac, 0xad, 0xae, 0xaf, 0xb2, 0xb3,
  0xb4, 0xb5, 0xb6, 0xb7, 0xb9, 0xba, 0xbb, 0xbc,
  0xbd, 0xbe, 0xbf, 0xcb, 0xcd, 0xce, 0xcf, 0xd3,
  0xd6, 0xd7, 0xd9, 0xda, 0xdb, 0xdc, 0xdd, 0xde,
  0xdf, 0xe5, 0xe6, 0xe7, 0xe9, 0xea, 0xeb, 0xec,
  0xed, 0xee, 0xef, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6,
  0xf7, 0xf9, 0xfa, 0xfb, 0xfc, 0xfd, 0xfe, 0xff
};

const unsigned char luet[] PROGMEM = {
  0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f,
  0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x1c, 0x1d, 0x1e, 0x1f,
  0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x2b, 0x2c, 0x2d, 0x2e, 0x2f,
  0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x3b, 0x3c, 0x3d, 0x3e, 0x3f,
  0x40, 0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x4b, 0x4c, 0x4d, 0x4e, 0x4f,
  0x50, 0x51, 0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x5b, 0x5c, 0x5d, 0x5e, 0x5f,
  0x60, 0x61, 0x62, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6a, 0x6b, 0x6c, 0x6d, 0x6e, 0x6f,
  0x70, 0x71, 0x72, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x7b, 0x7c, 0x7d, 0x7e, 0x7f,
  0x80, 0x81, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x8b, 0x8c, 0x8d, 0x8e, 0x8f,
  0x90, 0x91, 0x92, 0x93, 0x94, 0x95, 0x00, 0x01, 0x98, 0x99, 0x02, 0x03, 0x9c, 0x04, 0x05, 0x06,
  0xa0, 0xa1, 0xa2, 0xa3, 0xa4, 0xa5, 0x07, 0x08, 0xa8, 0xa9, 0xaa, 0x09, 0x0a, 0x0b, 0x0c, 0x0d,
  0xb0, 0xb1, 0x0e, 0x0f, 0x10, 0x11, 0x12, 0x13, 0xb8, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a,
  0xc0, 0xc1, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0x1b, 0xcc, 0x1c, 0x1d, 0x1e,
  0xd0, 0xd1, 0xd2, 0x1f, 0xd4, 0xd5, 0x20, 0x21, 0xd8, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28,
  0xe0, 0xe1, 0xe2, 0xe3, 0xe4, 0x29, 0x2a, 0x2b, 0xe8, 0x2c, 0x2d, 0x2e, 0x2f, 0x30, 0x31, 0x32,
  0xf0, 0xf1, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0xf8, 0x39, 0x3a, 0x3b, 0x3c, 0x3d, 0x3e, 0x3f
};

void drivereinit1(){
  drivedisk1.slot = 6;
  drivedisk1.drive = 1;
  drivedisk1.volume_number = 254;
  drivedisk1.track        = 34;
  drivedisk1.phase        = 35 * 2 - 1;
  drivedisk1.bytepointer  = 0;
  drivedisk1.writeprotected = false;
  drivedisk1.access = true;
  drivedisk1.tempFile.close();
  drivelatch      = 0xaa;
  drivelatch0ee   = 0;
}

void drivereinit2(){
  drivedisk2.slot = 6;
  drivedisk2.drive = 2;
  drivedisk2.volume_number = 254;
  drivedisk2.track        = 34;
  drivedisk2.phase        = 35 * 2 - 1;
  drivedisk2.bytepointer  = 0;
  drivedisk2.writeprotected = false;
  drivedisk2.access = true;
  drivedisk2.tempFile.close();
  drivelatch      = 0xaa;
  drivelatch0ee   = 0;
}

void driveinit(void) {
  if (!SD.begin(chipSelect)) {
    icardok = false;
    return;
  } else {
    icardok = true;
  }
  drivedisk1.slot = 6;
  drivedisk2.slot = 6;
  drivedisk1.drive = 1;
  drivedisk2.drive = 2;
  drivedisk1.volume_number = 254;
  drivedisk2.volume_number = 254;
  drivedisk1.track        = 34;
  drivedisk2.track        = 34;
  drivedisk1.phase        = 35 * 2 - 1;
  drivedisk2.phase        = 35 * 2 - 1;
  drivedisk1.bytepointer  = 0;
  drivedisk2.bytepointer  = 0;
  drivedisk1.writeprotected = false;
  drivedisk2.writeprotected = false;
  drivedisk1.access = true;
  drivedisk2.access = true;
  driveselect = 1;  /* select drive 1 */
  drivelatch      = 0xaa;
  drivelatch0ee   = 0;
} // driveinit

uint8_t driveempty(drivedisk *disk, char *filename) {        // set all bytes of emulated disk to 0xaa
  char fn[] = "diskbufX.bin";
  char c1[2];
  char *pch;
  
  itoa(disk->drive, &c1[0], 10);  // convert drive number to string
  fn[7] = c1[0];              // disk buffer name is 'diskbuf1.bin' or 'diskbuf2.bin'
  
  disk->type = DISKTYPENONE;              // set type to no disk present
  disk->changed = false;
  disk->tracksize = 0x186a;

 // search for converted nib file
    pch = strchr(filename,'.');
    pch[1]='n';pch[2]='i';pch[3]='b';
      if (disk->tempFile.open(filename, O_WRITE|O_READ)) {
//         Serial.println("Found");
         pch[1]='d';pch[2]='s';pch[3]='k';
         return 1;       
       }
  // open buffer file
//  Serial.print("Buffer file created:");
//  Serial.println(filename);
//  if ((&fn[0], O_CREAT|O_WRITE|O_READ)) {
  if (!disk->tempFile.open(filename, O_CREAT|O_WRITE|O_READ)) {
    //Serial.println(F("Failed to open buffer file on SD"));
    while (1);
  }
 
  disk->tempFile.seekSet(0);
  // initialized the buffer file
  for (int i = 0; i < 233472; i++) disk->tempFile.write(0xaa);
  pch[1]='d';pch[2]='s';pch[3]='k';
  return 0;
} // driveempty


void driveconvertsecnib(drivedisk *disk, uint8_t disk_volume) {
  uint8_t track;
  uint8_t sector;
  uint8_t sectorsit;
  uint32_t secpointer;
  uint32_t nibpointer;
  uint32_t zappointer;
  uint32_t happointer;
  uint8_t diskbyte;
  uint8_t btemp;

  secpointer = 0;
  // a total of 342 bytes are needed per for a 6-2 encoding of 256 bytes (256/6*8=341.3).
  //Serial.print("Disk type:");
  //Serial.println(disk->type);
  for ( track = 0; track < 35; track++ ) {
    for (sector = 0; sector < 16; sector++) {
      if (disk->type == DISKTYPEDOS ) 
        sectorsit = pgm_read_byte_near(&dospos[sector]);
      else 
        sectorsit = pgm_read_byte_near(&prodospos[sector]);      
      if (disk->tracksize == 0x1a00 ) // 0x1a00 = 6656 = 16 sectors/track * 416 byte/sector
        nibpointer        = (track * 0x1a00) + (sectorsit * 416 );
      else
        nibpointer        = (track * 0x1a00) + (sectorsit * 390 );
      
      disk->tempFile.seekSet(nibpointer);            // move the start of the record
      // nibpointer does not really needs to be increased below but kept for consistent checking for now
      disk->tempFile.write((uint8_t)0x00); nibpointer++;   // address field
      disk->tempFile.write(0xd5); nibpointer++;
      disk->tempFile.write(0xaa); nibpointer++;
      disk->tempFile.write(0x96); nibpointer++;
      disk->tempFile.write( ((disk_volume >> 1) & 0x55) | 0xaa ); nibpointer++;
      disk->tempFile.write( ( disk_volume       & 0x55) | 0xaa ); nibpointer++;
      disk->tempFile.write( ((track >> 1)       & 0x55) | 0xaa ); nibpointer++;
      disk->tempFile.write( ( track             & 0x55) | 0xaa ); nibpointer++;
      disk->tempFile.write( ((sectorsit >> 1)   & 0x55) | 0xaa ); nibpointer++;
      disk->tempFile.write( ( sectorsit         & 0x55) | 0xaa ); nibpointer++;
      disk->tempFile.write( (((disk_volume ^ track ^ sectorsit) >> 1)   & 0x55) | 0xaa ); nibpointer++;
      disk->tempFile.write( ( (disk_volume ^ track ^ sectorsit)         & 0x55) | 0xaa ); nibpointer++;
      disk->tempFile.write(0xde); nibpointer++;
      disk->tempFile.write(0xaa); nibpointer++;
      disk->tempFile.write(0xeb); nibpointer++;
      disk->tempFile.write((uint8_t)0x00); nibpointer++;     // gap
      disk->tempFile.write(0x01); nibpointer++;
      disk->tempFile.write((uint8_t)0x00); nibpointer++;
      disk->tempFile.write(0x01); nibpointer++;
      disk->tempFile.write((uint8_t)0x00); nibpointer++;
      disk->tempFile.write(0xd5); nibpointer++;     // write data prolog
      disk->tempFile.write(0xaa); nibpointer++;
      disk->tempFile.write(0xad); nibpointer++;
      //Serial.println("Finished writing header");
      
      for ( zappointer = 0; zappointer < 256; zappointer++) {     /* clear buffers */
        //Serial.println(zappointer);
        diskzap[zappointer]       = 0;
        diskhap[zappointer]       = 0;
      }
      //Serial.println("Buffer cleared");

      happointer = 2;
      do {
        for ( zappointer = 0; zappointer < 0x56; zappointer++) {
          happointer = (happointer - 1) & 0xff;
          disk->dataFile.seekSet((uint32_t)(secpointer + happointer)); // reads the raw disk image
          diskbyte = disk->dataFile.read();
          diskzap[zappointer] = (diskzap[zappointer] << 2)
                                | ((diskbyte & 0x1) << 1)
                                | ((diskbyte & 0x2) >> 1);
          diskhap[happointer] = diskbyte >> 2;
        }
      } while (happointer != 0);
      
      //Serial.println("Prepare to write");
      for ( zappointer = 0x56; zappointer > 0; zappointer--) {
        btemp = pgm_read_byte_near(&diskwit[diskzap[zappointer] ^ diskzap[zappointer - 1]]);
        disk->tempFile.write(btemp);
        nibpointer++;
      }
      btemp = pgm_read_byte_near(&diskwit[diskzap[0] ^ diskhap[0]]);
      disk->tempFile.write(btemp); nibpointer++;
      
      //Serial.println("zap array wrote");
      for (happointer = 1; happointer < 256; happointer++) {
        btemp = pgm_read_byte_near(&diskwit[diskhap[happointer] ^ diskhap[happointer - 1]]);
        //Serial.print("Byte:"); Serial.println(btemp);
        disk->tempFile.write(btemp);
        nibpointer++;
      }
      btemp = pgm_read_byte_near(&diskwit[diskhap[255]]);
      disk->tempFile.write(btemp); nibpointer++;

      disk->tempFile.write(0xde); nibpointer++;
      disk->tempFile.write(0xaa); nibpointer++;
      disk->tempFile.write(0xeb); nibpointer++;
      //Serial.println("hap array wrote");
      
      if (disk->tracksize == 0x1a00) {
        disk->tempFile.write((uint8_t)0x00); nibpointer++;
        disk->tempFile.write(0x01); nibpointer++;
        disk->tempFile.write((uint8_t)0x00); nibpointer++;
        for ( zappointer = 0; zappointer < 11; zappointer++) {
          disk->tempFile.write(0x01); nibpointer++;
          disk->tempFile.write((uint8_t)0x00); nibpointer++;
          disk->tempFile.write(0x01); nibpointer++;
          disk->tempFile.write((uint8_t)0x00); nibpointer++;
        }
      } else {
        disk->tempFile.write((uint8_t)0x00); nibpointer++;
        for ( zappointer = 0; zappointer < 5; zappointer++) {     /* write gap */
          disk->tempFile.write(0x01); nibpointer++;
          disk->tempFile.write((uint8_t)0x00); nibpointer++;
          disk->tempFile.write(0x01); nibpointer++;
          disk->tempFile.write((uint8_t)0x00); nibpointer++;
        }
      }
      //Serial.println("Gap filled");
      secpointer  = secpointer + 256;
    }  // end of sector loop
    
    if (disk->tracksize != 0x1a00) {
      for ( zappointer = 0; zappointer < 5; zappointer++) {
        disk->tempFile.write(0x01); nibpointer++;
        disk->tempFile.write((uint8_t)0x00); nibpointer++;
      }
      for ( zappointer = 0; zappointer < ((0x1a00 - 6250)); zappointer++)  /* fill rest of track */
        disk->tempFile.write(0xaa); nibpointer++;
    }
  } // end of track loop
}

uint8_t incpointer() {
  trackpointer++;
  bytecounter--;
  if (!bytecounter) {
    trackpointer = trackpointer - 0x1a00;
    bytecounter = 0x1a00;
    errorcounter++;
    if (errorcounter >= 2) {
      return 1;
    }
  }
  return 0;
} // incpointer

uint8_t driveload(drivedisk *disk, char *filename) {
// convert disk image and save it to the buffer file in 'nib' format on disk
// returns 0 if success, 1 if failed.
  uint8_t nibfileexist;
  
  uint32_t filesize;
  //Serial.print(F("Trying to open:"));
  //Serial.println(filename);
  if (icardok==0) return 1;

  if (!disk->dataFile.open(filename, O_READ | O_WRITE)) {
    //Serial.println(F("Cannot open disk image file."));
    return 1;
  } else {
    //Serial.println(F("Disk image opened"));
  }
  
  nibfileexist=driveempty(disk, filename);

  strcpy(&disk->filename[0], filename);  // save the filename

  // determine disk image type based on size of the file
  filesize = disk->dataFile.fileSize();
  //Serial.print(F("File size:"));
  //Serial.println(filesize);
  if (filesize < 143360) {
    //Serial.println(F("Incorrect disk file size"));
    disk->dataFile.close();
    return 1;
  }
  if (filesize < 218750) {
    if (strstr(filename, ".PO")) { // prodos format '.PO' 
      disk->type = DISKTYPEPRODOS;
      disk->tracksize = 0x186a;
      if (!nibfileexist) driveconvertsecnib(disk, disk->volume_number);
      disk->tempFile.sync();
      disk->dataFile.close();
    } else {                      // dos format
      disk->type = DISKTYPEDOS;
      disk->tracksize = 0x186a;
      if (!nibfileexist) driveconvertsecnib(disk, disk->volume_number);
      disk->tempFile.sync();
      disk->dataFile.close();
    }
    disk->changed = false;
  }
  //Serial.println(F("Disk image converted successfully"));
  //disk->tempFile.close();
  
  return 0;
}

uint8_t drivesave(drivedisk *disk)
{
  uint8_t track, sector, error;
  error = 0;
  if (!disk->dataFile.open(disk->filename, O_WRITE)) {
    //Serial.println(F("Failed to open file for write"));
    return 1;
  }
  for (track = 0; (track < 35) && (!error);  track++)
    for (sector = 0; (sector < 16) && (!error); sector++)
      disk->dataFile.seekSet(track*0x1000+sector*0x100);
      error = drivewritesector(disk, track, sector);
  return error;
}

uint8_t drivewritesector(drivedisk *disk, uint8_t track, uint8_t sector)
{
  uint8_t headerfound;
  uint8_t rvolume, rtrack, rsector, rchecksum, diskbyte;
  uint8_t zappointer, happointer;
  //uint8_t diskzap[256];
  //uint8_t diskhap[256];
  
  if (track > 34) {
    //Serial.println(F("Track>34"));
    return 1;
  }
  if (sector > 15) {
    //Serial.println(F("Sector>15"));
    return 1;
  }
  trackpointer = track * 0x1a00;
  disk->tempFile.seekSet(trackpointer);
  bytecounter = 0x1a00;
  errorcounter = 0;

  do {
    headerfound = false;
    do {
      if (disk->tempFile.read() == 0xd5) {
        if (incpointer() != 0) {
//          Serial.println(F("Sector header prolog byte AA not found"));
//          Serial.print(F("Sector:"));
//          Serial.print(sector);
//          Serial.print(F(" Track:"));
//          Serial.print(track);
          return 1;
        }
        if (disk->tempFile.read() == 0xaa) {
          if (incpointer() != 0) {
//            Serial.println(F("Sector header prolog byte 96 not found"));
//            Serial.print(F("Sector:"));
//            Serial.print(sector);
//            Serial.print(F(" Track:"));
//            Serial.print(track);
            return 1;
          }
          if (disk->tempFile.read() == 0x96) {
            headerfound = 1;
          }

        }
      } else {
        if (incpointer()) {
//          Serial.println(F("Sector header prolog byte D5 not found"));
          return 1;
        }
      }
    } while (!headerfound);
    incpointer();
    rvolume = ( disk->tempFile.read() << 1) | 1;
    incpointer();
    rvolume = disk->tempFile.read() & rvolume;
    incpointer();
    rtrack = ( disk->tempFile.read() << 1) | 1;
    incpointer();
    rtrack = disk->tempFile.read() & rtrack;
    incpointer();
    rsector = ( disk->tempFile.read() << 1) | 1;
    incpointer();
    rsector = disk->tempFile.read() & rsector;
    incpointer();
    rchecksum = (disk->tempFile.read() << 1) | 1;
    incpointer();
    rchecksum = disk->tempFile.read() & rchecksum;
    if (rvolume ^ rtrack ^ rsector ^ rchecksum) {
//      Serial.print(F("Checksum error in sector header"));
//      Serial.print(track); Serial.print(" ");
//      Serial.println(sector);
      return 1;
    }
    if (rtrack != track) {
//      Serial.print(F("Incorrect track number in sector header"));
//      Serial.print(track); Serial.print(" ");
//      Serial.println(sector);
      return 1;
    }
  } while (rsector != sector);
  /* sector header found. Now look for data header */
  headerfound = 0;
  do {
    if (disk->tempFile.read() == 0xd5) {
      if (incpointer()) {
//        Serial.println(F("Data header prolog byte AA not found"));
//        Serial.print(F("Sector:"));
//        Serial.print(sector);
//        Serial.print(F(" Track:"));
//        Serial.print(track);
        return 1;
      }
      if (disk->tempFile.read() == 0xaa) {
        if (incpointer()) {
//          Serial.println(F("Sector header prolog byte AD not found"));
//          Serial.print(F("Sector:"));
//          Serial.print(sector);
//          Serial.print(F(" Track:"));
//          Serial.print(track);
          return 1;
        }
        if (disk->tempFile.read() == 0xad) {
          headerfound = 1;
        }
      }
    }
    else {
      if (incpointer()) {
//        Serial.println(F("Sector header prolog byte D5 not found"));
        return 1;
      }
    }
  } while (!headerfound);
  diskbyte = 0;
  for (zappointer = 0x55; zappointer >= 0; zappointer--) {
    incpointer();
    diskbyte = diskbyte ^ pgm_read_byte_near(&luet[disk->tempFile.read()]);
    diskzap[zappointer] = diskbyte;
  }
  for (happointer = 0; happointer < 0x100; happointer++) {
    incpointer();
    diskbyte = diskbyte ^ pgm_read_byte_near(&luet[disk->tempFile.read()]);
    diskhap[happointer] = diskbyte;
  }
  incpointer();
  diskbyte = diskbyte ^ pgm_read_byte_near(&luet[disk->tempFile.read()]);
  if (diskbyte) {
//    Serial.print(F("Checksum error in sector header"));
//    Serial.print(track); Serial.print(" ");
//    Serial.println(sector);
    return 1;
  }
  zappointer = 0x56;
  for (happointer = 0; happointer < 0x100; happointer++) {
    zappointer--;
    if (zappointer < 0) {
      zappointer = 0x55;
    }
    disk->dataFile.write(
                        (diskhap[happointer] << 2)
                             | ((diskzap[zappointer] & 1) << 1)
                             | ((diskzap[zappointer] & 2) >> 1));
    diskzap[zappointer] = diskzap[zappointer] >> 2;
  }
  return 0;
}

void String_Upper(char string[]) 
{
  int i = 0;
 
  while (string[i] != '\0') 
  {
      if (string[i] >= 'a' && string[i] <= 'z') {
          string[i] = string[i] - 32;
      }
        i++;
  }
}

uint8_t file_list(char *sfilelist[20])
//uint8_t file_list()
{
  int nfile;
  char f[13];
  nfile=0;
  SD.vwd()->rewind();
  while (nfile<20 && sfile.openNext(SD.vwd(), O_READ)) {
    if (!sfile.isDir()) {
      sfile.getSFN(f);
      String_Upper(f);
      if (strstr(f,".DSK")!=NULL) {
        f[13]='\0';
        strcpy(sfilelist[nfile],f);
        nfile++;
      }
    }
    sfile.close();
  }
//  Serial.println(nfile);
  return nfile;
}
