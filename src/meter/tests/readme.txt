# The README's pictures, from the simulator: `./build.sh pictures` runs this script and copies what it shoots to
# docs/images (readme-NAME.png as NAME.png). Run with the other scripts, it stays in step with the screen.
sim profile dm858
noise 0.0003
# (the second measurement is the simulator's alone: the screen as the meter has it)
second none
key dcv
# (the meter's own network, not that of the machine the script runs on: a wire and its address)
net lan 192.0.2.10

# DC volts swinging slowly between 20 and 100 mV, a cycle in 55 s: the trend's minute holds one, and the picture is
# taken on its way up. The page opens with it, dark or light as its reader's GitHub is; the third is the themes'
swing 0.020 0.100 550 1635
expect function DCV
shot target/test-shots/readme-measure-dark.png
theme light
shot target/test-shots/readme-measure-light.png
theme candy
shot target/test-shots/readme-measure-candy.png
theme dark

# the curtain: a stick in and the readings being logged to it
usb target/test-sticks/readme KINGSTON
press Curtain
press Logging
frames 50
shot target/test-shots/readme-curtain.png
press STOP
press USB stick
press EJECT
press CLOSE
press Close curtain

# DC power's energy: a battery through a load for ten minutes, its volts and amps beside the watts
input 3.71 0.0846
press DCW
frames 40
press Energy
expect section energy
press RESET
frames 6000
shot target/test-shots/readme-energy.png
press Trend

# a minute of a steady 5 V as a histogram
input 5
press DCV
frames 40
press CLEAR
key run
frames 600
press Histogram
expect section histogram
shot target/test-shots/readme-histogram.png

# the limit test: 5 V supplies one after another on the 10 V range, the leads off between them, one of them over
press AUTO
press 10 V
press Limits
expect section limits
press Limit test
press Low limit
press 4
press Point
press 9
press V
press OK
press High limit
press 5
press Point
press 1
press V
press OK
input 0
frames 10
press CLEAR
key run
input 5.02
frames 15
input 0
frames 4
input 4.97
frames 15
input 0
frames 4
input 5.04
frames 15
input 0
frames 4
input 4.99
frames 15
input 0
frames 4
input 5.01
frames 15
input 0
frames 4
input 5.13
frames 15
input 0
frames 4
input 4.98
frames 15
input 0
frames 4
input 5.02
frames 15
shot target/test-shots/readme-limits.png
press Limit test
press Trend

# a sensor of the user's own: a pressure transmitter, 4 to 20 mA, read in bar
usens load tests/data/sensors.txt
usens use 1
input 0.012
frames 60
expect function SENSOR
press Sensor
expect section sensor
press Your sensors
frames 150
shot target/test-shots/readme-sensor.png
