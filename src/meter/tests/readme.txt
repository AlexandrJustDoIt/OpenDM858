# The README's pictures, from the simulator: `./build.sh pictures` runs this script and copies what it shoots to
# docs/images (readme-NAME.png as NAME.png). Run with the other scripts, it stays in step with the screen.
sim profile dm858
noise 0.0003
key dcv
# (the meter's own network, not that of the machine the script runs on: a wire and its address)
net lan 192.0.2.10

# DC volts swinging slowly between 20 and 100 mV, a cycle in 55 s: the trend's minute holds one, and the picture is
# taken on its way up; the same in the three themes
swing 0.020 0.100 550 1635
shot target/test-shots/readme-measure-dark.png
theme light
shot target/test-shots/readme-measure-light.png
theme candy
shot target/test-shots/readme-measure-candy.png
theme dark

# the curtain: a stick in and the readings being logged to it, then the network's details in the messages' place
usb target/test-sticks/readme KINGSTON
press Curtain
press Logging
frames 50
shot target/test-shots/readme-curtain.png
press Network
shot target/test-shots/readme-curtain-network.png
press CLOSE
press STOP
press USB stick
press EJECT
press CLOSE
press Close curtain
# and pulled half way down by its handle: the screen under it goes on
finger 0 down 512 20
finger 0 move 512 310
shot target/test-shots/readme-curtain-pulled.png
finger 0 move 512 20
finger 0 up 512 20

# the Display settings over it
press Menu
press Display
shot target/test-shots/readme-settings-display.png
press Close

# a 500 uF capacitor: REL taken with the leads open, as the data sheet asks - once they have a reading (a capacitance
# gate takes most of a second, autorange a few) - then the capacitor, and a clear so the trend and the statistics are
# the capacitor's alone
input 0
press CAP
frames 200
press REL
input 0.0005
frames 20
press CLEAR
# a key takes the clear's message off the screen
key run
frames 150
shot target/test-shots/readme-cap-dark.png
theme light
shot target/test-shots/readme-cap-light.png
theme dark
press REL

# a 500 Hz generator on the 750 V input range (in AUTO the simulator holds the counter on the 100 mV input range, which
# 500 overloads)
press FREQ
press AUTO
press 750 V
input 500
frames 150
shot target/test-shots/readme-freq-dark.png

# DC power: a load on 5 V drawing 84.6 mA, its volts and amps beside the watts; then AC power's energy on its own tab,
# in the light theme
input 5.02 0.0846
press DCW
frames 150
shot target/test-shots/readme-power-dark.png
input 12 0.045
press ACW
press Energy
frames 150
theme light
shot target/test-shots/readme-energy-light.png
theme dark
press Trend
