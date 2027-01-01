#ifndef DISK_H
#define DISK_H
// DISK types
#define DISKTYPENONE    0
#define DISKTYPEDOS     1
#define DISKTYPEPRODOS  2
#define DISKTYPENIBBLE  3
#define DISKTYPENIBBLE2 4
#include "SdFat.h"
// **** public type definition
typedef struct {
  uint8_t slot;  /* slot number, 6 */
  uint8_t drive; /* drive index, 1 or 2 */
  uint8_t type;  /* disk type, see above */
  uint8_t volume_number; /* disk volume number 0-254 */
  uint8_t  phase; /* motor phase 0-3 */
  uint16_t  tracksize; /* */
  uint8_t  track; /*0-34*/
  uint32_t bytepointer;
  uint8_t access; /* read=1, write=0 */
  uint8_t changed;
  uint8_t writeprotected;
  char filename[12];
  SdFile dataFile; /* disk image on SD associated with the drive */
  SdFile tempFile;
} drivedisk;
#endif
