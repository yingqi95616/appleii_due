void soundinit()
{
  pinMode(SPEAKER_PIN, OUTPUT);
  speakerpin_toggle=HIGH; 
}
// from https://forum.arduino.cc/index.php?topic=315049.0
inline void digitalWriteDirect(int pin, boolean val){
  if(val) g_APinDescription[pin].pPort -> PIO_SODR = g_APinDescription[pin].ulPin;
  else    g_APinDescription[pin].pPort -> PIO_CODR = g_APinDescription[pin].ulPin;
}

void soundclick()
{
  digitalWriteDirect(SPEAKER_PIN,speakerpin_toggle);
  speakerpin_toggle=1-speakerpin_toggle;
}
