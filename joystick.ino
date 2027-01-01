void joystickinit()
{
  int i;
  long xacc, yacc;
  xacc=0; yacc=0;
  // get a 3.3V voltage reference
  // this connects to the joystick +VCC
  pinMode(V33_REF,OUTPUT);
  digitalWrite(V33_REF, HIGH);
  // determine the shift in the mid-posiition value
  for (i=0;i<100;i++) {
      xacc += analogRead(JOYSTICK0_X);
      yacc += analogRead(JOYSTICK0_Y);
  }
  jy0_x_0 = 512-round(xacc/100.0);
  jy0_y_0 = 512-round(yacc/100.0); 

  xacc=0; yacc=0;
  for (i=0;i<100;i++) {
      xacc += analogRead(JOYSTICK1_X);
      yacc += analogRead(JOYSTICK1_Y);
  }
  jy1_x_0 = 511-round(xacc/100.0);
  jy1_y_0 = 511-round(yacc/100.0); 
  
  //Serial.print("Joystick 0 delta x0:");
  //Serial.print(jy0_x_0);
  //Serial.print("  Joystick 0 delta y0:");
  //Serial.println(jy0_y_0);
}
