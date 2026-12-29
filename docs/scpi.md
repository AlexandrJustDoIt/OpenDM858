# Remote control: SCPI over the network

A program - Python with PyVISA, LabVIEW, a test system - sets the meter up, triggers it and reads its readings over
the network, with the SCPI commands bench meters use. The meter speaks Keysight's Truevolt language (the commands of
the 34460A, 34461A, 34465A and 34470A, which Rigol's DM858 guide follows too), or the classic HP 34401A's.

## Connecting

| Transport | VISA address | Ports |
|---|---|---|
| VXI-11, what a VISA library opens for an instrument | `TCPIP::<address>::INSTR` | portmapper 111, core channel 1024, abort channel 1025 |
| The raw socket | `TCPIP::<address>::5025::SOCKET` | 5025 |

A program message ends at a newline (over VXI-11 also at the END flag of a write); a response ends in one newline.
Several commands go in one message apart by `;`, and the answers of its queries come back in one response, apart by
`;`.

What a client sent whole still runs when it ends the connection right after it. A socket client that ends only its own
side, as `echo "READ?" | nc -N <address> 5025` does, gets its answers first: for up to 10 s, or until a client that
connected later sends something.

A client that sends faster than the meter works has to wait. With 1000 of its messages still to run the meter reads no
further on its connection until some have, and a VXI-11 write takes that long too, up to its timeout.

```python
import pyvisa

rm = pyvisa.ResourceManager()           # or pyvisa.ResourceManager("@py") with pyvisa-py
dmm = rm.open_resource("TCPIP::<address>::INSTR")
print(dmm.query("*IDN?"))               # RIGOL TECHNOLOGIES,DM858,<serial>,OpenDM858 <version>
dmm.write("CONF:VOLT:DC 10")            # DC volts, 10 V range, the default integration time
print(dmm.query("READ?"))               # +1.49998600E+00
dmm.write("SAMP:COUN 100")
volts = dmm.query_ascii_values("READ?") # 100 readings
```

The servers run while Settings > Network > Programs has *Remote programs* on (on as the meter comes); the card shows
the VISA addresses and who is connected. The language is chosen there too (*Commands*); a program cannot change it.

## The languages

- **Keysight Truevolt**, the default: the measuring, triggering, math, memory, status and system commands of the
  Truevolt meters, for what this meter's hardware has. The DM858's own guide is a subset of it, so its scripts run.
- **HP 34401A**: the classic meter's commands, with its one-at-a-time math (`CALCulate:FUNCtion NULL|DB|DBM|AVERage|
  LIMit` and `CALCulate:STATe`) and its RS-232 `SYSTem:REMote`/`SYSTem:RWLock`.

`*IDN?` answers the hardware's maker and model with the meter's serial number and OpenDM858's version. A program that
checks for a 34401A can have one: `SYSTem:IDENtify HP34401A` makes `*IDN?` answer as a 34401A.

## Measuring

- `CONFigure:<function> [<range>[,<resolution>]]` sets a measurement up as a Truevolt does: the function with its range
  and resolution, one reading per `READ?`, the trigger immediate, the math and the function's null off.
- `READ?` starts an acquisition and answers its readings; `MEASure:<function>?` is `CONFigure` then `READ?`;
  `INITiate` starts one into the reading memory and `FETCh?` answers it when it is done.
- An acquisition takes `TRIGger:COUNt` triggers of `SAMPle:COUNt` readings each. The trigger is immediate or a bus
  trigger (`*TRG`, VXI-11's device_trigger); the meter has no external trigger input.
- The reading memory keeps the last 500,000 readings of an acquisition: `DATA:POINts?` counts them, `R?` and
  `DATA:REMove?` take the oldest out (the latter can wait for them), `DATA:LAST?` is the newest with its unit.
- `FORMat:DATA REAL,64` sends readings as a block of 64-bit doubles (`FORMat:BORDer` sets their byte order).
- The values are the meter's own:
  - a range holds the value asked for (the smallest that does), and a value beyond the last range sets the last
    and says so (-222);
  - the integration time is 0.4, 5 or 20 power-line cycles (Fast, Medium, Slow), a value between rounding up, so a
    reading never integrates shorter than asked;
  - a resolution picks the fastest rate that reaches it on the range in use;
  - frequency and period take an aperture of 25, 100 or 400 ms: the counter's gate, which runs on to the end of the
    input's cycle ([dm858-hy3131.md](dm858-hy3131.md#how-each-function-is-measured)).
- Each function keeps its own range, integration time, null and secondary value, as on a Truevolt: setting the AC
  range while measuring DC volts changes nothing until AC volts is selected.
- Over SCPI, dB and dBm work in autorange too; the screen's MATH list keeps them for a fixed range.
- `UNIT:TEMPerature C|F|K` is the meter's temperature unit, the one Settings > Measurement > Temperature > Unit sets:
  the Sensor function reads in it, so the readings, the statistics, the limits and the null value are all in it.
- While the Sensor function reads by a user's sensor (Settings > Measurement > User sensors), its readings are in the
  sensor's own unit, not temperatures: `TEMPerature:TRANsducer:TYPE?` answers `USER`,
  `TEMPerature:TRANsducer:USER:UNIT?` names the unit, `DATA:LAST?` writes it after the value, and `UNIT:TEMPerature`
  leaves them as they are. The meter's controls pick the sensor.
- `HCOPy:SDUMp:DATA?` sends the screen as a PNG (or BMP) block.

## Who controls the meter

- A program's first message takes the meter **REMOTE**. The screen says so - RUN becomes LOCAL, a prompt glyph sits
  on the rail, the curtain names the program - and is for looking: the views, the curtain and the settings' pages
  stay; what changes the measurement, or what a program sets, is dim and says why when it is touched. On the panel,
  SHIFT is LOCAL and every other key is locked.
- The program runs the trigger system from its first `CONFigure`, `INITiate`, `READ?`, `MEASure?`, `ABORt` or `*RST`
  on: the meter's own free run stops, and readings are taken when the program triggers them. Before that - a program
  that only asks `*IDN?` - the meter goes on measuring as it was.
- **LOCAL** gives the meter back to the panel, running free again: the rail's LOCAL, the panel's SHIFT, the
  curtain's LOCAL, `SYSTem:LOCal`, VXI-11's device_local, or the last program closing its connection. A program that
  stays connected takes the meter again with its next command. The 34401A's `SYSTem:RWLock` locks LOCAL out until the
  program releases it.
- `DISPlay OFF` darkens the screen but for one line and LOCAL; the meter measures on. LOCAL or `DISPlay ON` brings it
  back. `LXI:IDENtify ON` blinks the program's glyph and says in the curtain that a program asks where the meter is,
  until STOP, LOCAL or `LXI:IDENtify OFF`.
- The settings a program changes are kept the way the panel's are: saved once its changes stop, and at LOCAL.

## Status and errors

- The IEEE 488.2 status model: the Status Byte (`*STB?`, VXI-11's device_readstb), the Standard Event Status Register
  (`*ESR?`, `*ESE`), service request enables (`*SRE`), and the SCPI operation and questionable registers with the
  Truevolt's bits (measuring, waiting for a trigger, memory threshold; the overloads, the limits, the memory
  overflow).
- Each connection has its own error queue, as on Keysight's meters: twenty errors, the last place saying -350 when
  more came. `SYSTem:ERRor?` reads them; the texts are Keysight's.
- A command the meter knows but cannot carry out answers -203 ("feature not available on this model"); one for
  hardware it does not have, -241. A command it does not know at all is -113.
- Over VXI-11, a read with nothing to read and nothing running ends at once with an I/O timeout and -420 (Query
  UNTERMINATED); a new message while the last response is unread drops that response (-410, Query INTERRUPTED).
- VXI-11 locks (`device_lock`, a link created with lockDevice) keep the other links out, waiting up to their
  lock_timeout. Service requests over VXI-11 are not supported: poll `*STB?`.

## Finding the meter

- VXI-11 discovery: the portmapper answers the broadcast VISA libraries send.
- mDNS (DNS-SD): `_lxi._tcp`, `_vxi-11._tcp`, `_scpi-raw._tcp` and `_http._tcp`, with the maker, model, serial number
  and firmware; the meter answers for `<host name>.local`. `LXI:MDNS:*` reads and sets it.
- The LXI identification document at `http://<address>/lxi/identification`. The meter is not LXI-certified; tools read
  the document to show an instrument's details.

## Without a meter

`opendm858 --serve` runs the app with the simulated front end, its screen in a browser, and answers SCPI on this
machine (`127.0.0.1:5025`): a script can be written against it. `--scpi ADDR` moves the socket (`off`: no SCPI);
`--vxi11 PORT` adds VXI-11 with its portmapper on a port of its own (111 needs root). On the meter the same options
come as `OPEN_DM_SCPI` and `OPEN_DM_VXI11`.

## Command reference

<!-- generated from the command tables (src/app/dmm/src/scpi/reference.rs): edit those, not this -->

### Keysight Truevolt (the default)

340 commands.

#### IEEE 488.2 common commands

| Command | Parameters | What it does |
|---|---|---|
| `*CAL`, `*CAL?` |  | Not available: State storage and calibration (-203) |
| `*CLS` |  | Clears the event registers and the error queue |
| `*ESE`, `*ESE?` | `<enable_value>` | Which standard events reach the Status Byte |
| `*ESR?` |  | The Standard Event Status Register, read and cleared |
| `*IDN?` |  | Maker, model, serial number, firmware |
| `*LRN`, `*LRN?` |  | Not available: State storage and calibration (-203) |
| `*OPC`, `*OPC?` |  | Operation complete: sets the event bit (*OPC) or answers 1 (*OPC?) when the acquisition is done |
| `*OPT?` |  | Installed options: none |
| `*PSC`, `*PSC?` | `{0\|1}` | Power-on status clear |
| `*RCL`, `*RCL?` |  | Not available: State storage and calibration (-203) |
| `*RST` |  | Factory reset of the measurement settings |
| `*SAV`, `*SAV?` |  | Not available: State storage and calibration (-203) |
| `*SRE`, `*SRE?` | `<enable_value>` | Which Status Byte bits request service |
| `*STB?` |  | The Status Byte |
| `*TRG` |  | A bus trigger (TRIGger:SOURce BUS) |
| `*TST?` |  | Self-test: +0 when the front end answers |
| `*WAI` |  | Waits until the acquisition is done |

#### ABORt

| Command | Parameters | What it does |
|---|---|---|
| `ABORt` |  | Stops the acquisition; the trigger system idles |

#### CALCulate

| Command | Parameters | What it does |
|---|---|---|
| `CALCulate:AVERage:ALL?` |  | Mean, standard deviation, minimum and maximum |
| `CALCulate:AVERage:AVERage?` |  | Mean |
| `CALCulate:AVERage:CLEar[:IMMediate]` |  | Clears the statistics |
| `CALCulate:AVERage:COUNt?` |  | Readings counted |
| `CALCulate:AVERage:MAXimum?` |  | Maximum |
| `CALCulate:AVERage:MINimum?` |  | Minimum |
| `CALCulate:AVERage:PTPeak?` |  | Peak to peak |
| `CALCulate:AVERage:SDEViation?` |  | Standard deviation |
| `CALCulate:AVERage[:STATe]`, `CALCulate:AVERage[:STATe]?` | `{OFF\|ON}` | Statistics of the readings: on clears them |
| `CALCulate:CLEar[:IMMediate]` |  | Clears the statistics and the limit failures |
| `CALCulate:LIMit:CLEar[:IMMediate]` |  | Clears the limit failures |
| `CALCulate:LIMit:LOWer[:DATA]`, `CALCulate:LIMit:LOWer[:DATA]?` | `{<value>\|MIN\|MAX\|DEF}` | The lower limit |
| `CALCulate:LIMit:UPPer[:DATA]`, `CALCulate:LIMit:UPPer[:DATA]?` | `{<value>\|MIN\|MAX\|DEF}` | The upper limit |
| `CALCulate:LIMit[:STATe]`, `CALCulate:LIMit[:STATe]?` | `{OFF\|ON}` | Limit test of the readings |
| `CALCulate:SCALe:DB:REFerence`, `CALCulate:SCALe:DB:REFerence?` | `{<reference>\|MIN\|MAX\|DEF}` | dB's reference, in dBm |
| `CALCulate:SCALe:DBM:REFerence`, `CALCulate:SCALe:DBM:REFerence?` | `{<reference>\|MIN\|MAX\|DEF}` | The reference resistance of dBm and dB, ohm |
| `CALCulate:SCALe:FUNCtion`, `CALCulate:SCALe:FUNCtion?` | `{DB\|DBM}` | The scaling: dB (dBm less the dB reference) or dBm (PCT and SCALe are not available) |
| `CALCulate:SCALe:GAIN`, `CALCulate:SCALe:GAIN?` |  | Not available: Percent and linear scaling (-203) |
| `CALCulate:SCALe:OFFSet`, `CALCulate:SCALe:OFFSet?` |  | Not available: Percent and linear scaling (-203) |
| `CALCulate:SCALe:REFerence`, `CALCulate:SCALe:REFerence?` |  | Not available: Percent and linear scaling (-203) |
| `CALCulate:SCALe:REFerence:AUTO`, `CALCulate:SCALe:REFerence:AUTO?` |  | Not available: Percent and linear scaling (-203) |
| `CALCulate:SCALe:UNIT`, `CALCulate:SCALe:UNIT?` |  | Not available: Percent and linear scaling (-203) |
| `CALCulate:SCALe:UNIT:STATe`, `CALCulate:SCALe:UNIT:STATe?` |  | Not available: Percent and linear scaling (-203) |
| `CALCulate:SCALe[:STATe]`, `CALCulate:SCALe[:STATe]?` | `{OFF\|ON}` | The scaling on or off |
| `CALCulate:SMOothing:RESPonse`, `CALCulate:SMOothing:RESPonse?` | `{SLOW\|MEDium\|FAST}` | The moving average's length: 100, 50 or 10 readings |
| `CALCulate:SMOothing[:STATe]`, `CALCulate:SMOothing[:STATe]?` | `{OFF\|ON}` | A moving average of the readings (off: the meter's own filtering) |
| `CALCulate:TCHart[:STATe]`, `CALCulate:TCHart[:STATe]?` |  | Not available: Histogram and trend chart over SCPI (-203) |
| `CALCulate:TRANsform:HISTogram:ALL`, `CALCulate:TRANsform:HISTogram:ALL?` |  | Not available: Histogram and trend chart over SCPI (-203) |
| `CALCulate:TRANsform:HISTogram:CLEar[:IMMediate]`, `CALCulate:TRANsform:HISTogram:CLEar[:IMMediate]?` |  | Not available: Histogram and trend chart over SCPI (-203) |
| `CALCulate:TRANsform:HISTogram:COUNt`, `CALCulate:TRANsform:HISTogram:COUNt?` |  | Not available: Histogram and trend chart over SCPI (-203) |
| `CALCulate:TRANsform:HISTogram:DATA`, `CALCulate:TRANsform:HISTogram:DATA?` |  | Not available: Histogram and trend chart over SCPI (-203) |
| `CALCulate:TRANsform:HISTogram:POINts`, `CALCulate:TRANsform:HISTogram:POINts?` |  | Not available: Histogram and trend chart over SCPI (-203) |
| `CALCulate:TRANsform:HISTogram:RANGe:AUTO`, `CALCulate:TRANsform:HISTogram:RANGe:AUTO?` |  | Not available: Histogram and trend chart over SCPI (-203) |
| `CALCulate:TRANsform:HISTogram:RANGe:LOWer`, `CALCulate:TRANsform:HISTogram:RANGe:LOWer?` |  | Not available: Histogram and trend chart over SCPI (-203) |
| `CALCulate:TRANsform:HISTogram:RANGe:UPPer`, `CALCulate:TRANsform:HISTogram:RANGe:UPPer?` |  | Not available: Histogram and trend chart over SCPI (-203) |
| `CALCulate:TRANsform:HISTogram[:STATe]`, `CALCulate:TRANsform:HISTogram[:STATe]?` |  | Not available: Histogram and trend chart over SCPI (-203) |

#### CALibration

| Command | Parameters | What it does |
|---|---|---|
| `CALibration:ADC`, `CALibration:ADC?` |  | Not available: Calibration over SCPI: the meter's Calibration page does it (-203) |
| `CALibration:COUNt`, `CALibration:COUNt?` |  | Not available: Calibration over SCPI: the meter's Calibration page does it (-203) |
| `CALibration:DATE`, `CALibration:DATE?` |  | Not available: Calibration over SCPI: the meter's Calibration page does it (-203) |
| `CALibration:SECure:CODE`, `CALibration:SECure:CODE?` |  | Not available: Calibration over SCPI: the meter's Calibration page does it (-203) |
| `CALibration:SECure:STATe`, `CALibration:SECure:STATe?` |  | Not available: Calibration over SCPI: the meter's Calibration page does it (-203) |
| `CALibration:STORe`, `CALibration:STORe?` |  | Not available: Calibration over SCPI: the meter's Calibration page does it (-203) |
| `CALibration:STRing`, `CALibration:STRing?` |  | Not available: Calibration over SCPI: the meter's Calibration page does it (-203) |
| `CALibration:TEMPerature`, `CALibration:TEMPerature?` |  | Not available: Calibration over SCPI: the meter's Calibration page does it (-203) |
| `CALibration:TIME`, `CALibration:TIME?` |  | Not available: Calibration over SCPI: the meter's Calibration page does it (-203) |
| `CALibration:VALue`, `CALibration:VALue?` |  | Not available: Calibration over SCPI: the meter's Calibration page does it (-203) |

#### CALibration[

| Command | Parameters | What it does |
|---|---|---|
| `CALibration[:ALL]`, `CALibration[:ALL]?` |  | Not available: Calibration over SCPI: the meter's Calibration page does it (-203) |

#### CONFigure

| Command | Parameters | What it does |
|---|---|---|
| `CONFigure?` |  | The function, range and resolution set up: "VOLT +1.00000000E+01,+1.00000000E-04" |
| `CONFigure:CAPacitance` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | Sets up a measurement: the function, range and resolution; one reading per READ?, the math off |
| `CONFigure:CONTinuity` |  | Sets up a measurement: the function, range and resolution; one reading per READ?, the math off |
| `CONFigure:CURRent:AC` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | Sets up a measurement: the function, range and resolution; one reading per READ?, the math off |
| `CONFigure:CURRent[:DC]` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | Sets up a measurement: the function, range and resolution; one reading per READ?, the math off |
| `CONFigure:DC` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | Sets up a measurement: the function, range and resolution; one reading per READ?, the math off |
| `CONFigure:DIODe` |  | Sets up a measurement: the function, range and resolution; one reading per READ?, the math off |
| `CONFigure:FREQuency` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | Sets up a measurement: the function, range and resolution; one reading per READ?, the math off |
| `CONFigure:FRESistance` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | Sets up a measurement: the function, range and resolution; one reading per READ?, the math off |
| `CONFigure:PERiod` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | Sets up a measurement: the function, range and resolution; one reading per READ?, the math off |
| `CONFigure:POWer:AC` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | Sets up a measurement: the function, range and resolution; one reading per READ?, the math off |
| `CONFigure:POWer[:DC]` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | Sets up a measurement: the function, range and resolution; one reading per READ?, the math off |
| `CONFigure:RESistance` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | Sets up a measurement: the function, range and resolution; one reading per READ?, the math off |
| `CONFigure:TEMPerature` | `[{FRTD\|RTD\|FTHermistor\|THERmistor\|TCouple\|DEF}[,{<type>\|DEF}[,1[,{<resolution>\|DEF}]]]]` | Sets up a measurement: the function, range and resolution; one reading per READ?, the math off |
| `CONFigure:VOLTage[:DC]` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | Sets up a measurement: the function, range and resolution; one reading per READ?, the math off |
| `CONFigure:[VOLTage]:AC` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | Sets up a measurement: the function, range and resolution; one reading per READ?, the math off |

#### CONFigure[

| Command | Parameters | What it does |
|---|---|---|
| `CONFigure[:VOLTage][:DC]:RATio`, `CONFigure[:VOLTage][:DC]:RATio?` |  | Not available: DC voltage ratio (the meter has no reference input) (-203) |

#### DATA

| Command | Parameters | What it does |
|---|---|---|
| `DATA:LAST?` |  | The last reading, with its unit |
| `DATA:POINts?` |  | Readings in the memory |
| `DATA:POINts:EVENt:THReshold`, `DATA:POINts:EVENt:THReshold?` | `<count>` | The memory threshold of the operation status register (bit 9) |
| `DATA:REMove?` | `<num_readings>[,WAIT]` | Takes the oldest readings out of the memory; WAIT waits for them |

#### DISPlay

| Command | Parameters | What it does |
|---|---|---|
| `DISPlay:TEXT:CLEar`, `DISPlay:TEXT:CLEar?` |  | Not available: Display text and views (-203) |
| `DISPlay:TEXT[:DATA]`, `DISPlay:TEXT[:DATA]?` |  | Not available: Display text and views (-203) |
| `DISPlay:VIEW`, `DISPlay:VIEW?` |  | Not available: Display text and views (-203) |

#### DISPlay[

| Command | Parameters | What it does |
|---|---|---|
| `DISPlay[:STATe]`, `DISPlay[:STATe]?` | `{OFF\|ON}` | The read-out shown or blanked |

#### FETCh

| Command | Parameters | What it does |
|---|---|---|
| `FETCh?` |  | The readings of the last acquisition, when it is done |

#### FORMat

| Command | Parameters | What it does |
|---|---|---|
| `FORMat:BORDer`, `FORMat:BORDer?` | `{NORMal\|SWAPped}` | The byte order of REAL blocks: most significant byte first, or last |

#### FORMat[

| Command | Parameters | What it does |
|---|---|---|
| `FORMat[:DATA]`, `FORMat[:DATA]?` | `{ASCii\|REAL}[,<length>]` | Readings as ASCII numbers (9 digits) or a block of 64-bit doubles |

#### HCOPy

| Command | Parameters | What it does |
|---|---|---|
| `HCOPy:SDUMp:DATA?` |  | The screen as an image, a block (PNG or BMP) |
| `HCOPy:SDUMp:DATA:FORMat`, `HCOPy:SDUMp:DATA:FORMat?` | `{PNG\|BMP}` | The screen image's format |

#### INITiate[

| Command | Parameters | What it does |
|---|---|---|
| `INITiate[:IMMediate]` |  | Starts an acquisition into the reading memory: trigger count x sample count readings |

#### LXI

| Command | Parameters | What it does |
|---|---|---|
| `LXI:IDENtify[:STATe]`, `LXI:IDENtify[:STATe]?` | `{OFF\|ON}` | Shows on the screen that this is the meter being looked for |
| `LXI:MDNS:ENABle`, `LXI:MDNS:ENABle?` | `{OFF\|ON}` | mDNS: the meter announces itself and its services on the network |
| `LXI:MDNS:HNAMe[:RESolved]?` |  | The mDNS host name in use |
| `LXI:MDNS:SNAMe:DESired`, `LXI:MDNS:SNAMe:DESired?` | `"<name>"` | The mDNS service name asked for |
| `LXI:MDNS:SNAMe[:RESolved]?` |  | The mDNS service name in use |
| `LXI:RESet`, `LXI:RESet?` |  | Not available: LAN settings over SCPI: the meter's Network page sets them (-203) |
| `LXI:RESTart`, `LXI:RESTart?` |  | Not available: LAN settings over SCPI: the meter's Network page sets them (-203) |

#### MEASure

| Command | Parameters | What it does |
|---|---|---|
| `MEASure:CAPacitance?` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | CONFigure, then READ? |
| `MEASure:CONTinuity?` |  | CONFigure, then READ? |
| `MEASure:CURRent:AC?` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | CONFigure, then READ? |
| `MEASure:CURRent[:DC]?` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | CONFigure, then READ? |
| `MEASure:DC?` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | CONFigure, then READ? |
| `MEASure:DIODe?` |  | CONFigure, then READ? |
| `MEASure:FREQuency?` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | CONFigure, then READ? |
| `MEASure:FRESistance?` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | CONFigure, then READ? |
| `MEASure:PERiod?` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | CONFigure, then READ? |
| `MEASure:POWer:AC?` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | CONFigure, then READ? |
| `MEASure:POWer[:DC]?` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | CONFigure, then READ? |
| `MEASure:RESistance?` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | CONFigure, then READ? |
| `MEASure:TEMPerature?` | `[{FRTD\|RTD\|FTHermistor\|THERmistor\|TCouple\|DEF}[,{<type>\|DEF}[,1[,{<resolution>\|DEF}]]]]` | CONFigure, then READ? |
| `MEASure:VOLTage[:DC]?` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | CONFigure, then READ? |
| `MEASure:[VOLTage]:AC?` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | CONFigure, then READ? |

#### MEASure[

| Command | Parameters | What it does |
|---|---|---|
| `MEASure[:VOLTage][:DC]:RATio`, `MEASure[:VOLTage][:DC]:RATio?` |  | Not available: DC voltage ratio (the meter has no reference input) (-203) |

#### MMEMory

| Command | Parameters | What it does |
|---|---|---|
| `MMEMory:CATalog[:ALL]`, `MMEMory:CATalog[:ALL]?` |  | Not available: Files on the meter over SCPI (-203) |
| `MMEMory:CDIRectory`, `MMEMory:CDIRectory?` |  | Not available: Files on the meter over SCPI (-203) |
| `MMEMory:COPY`, `MMEMory:COPY?` |  | Not available: Files on the meter over SCPI (-203) |
| `MMEMory:DELete`, `MMEMory:DELete?` |  | Not available: Files on the meter over SCPI (-203) |
| `MMEMory:DOWNload:DATA`, `MMEMory:DOWNload:DATA?` |  | Not available: Files on the meter over SCPI (-203) |
| `MMEMory:DOWNload:FNAMe`, `MMEMory:DOWNload:FNAMe?` |  | Not available: Files on the meter over SCPI (-203) |
| `MMEMory:FORMat:READing:CSEParator`, `MMEMory:FORMat:READing:CSEParator?` |  | Not available: Files on the meter over SCPI (-203) |
| `MMEMory:FORMat:READing:INFormation`, `MMEMory:FORMat:READing:INFormation?` |  | Not available: Files on the meter over SCPI (-203) |
| `MMEMory:FORMat:READing:RLIMit`, `MMEMory:FORMat:READing:RLIMit?` |  | Not available: Files on the meter over SCPI (-203) |
| `MMEMory:LOAD:PREFerences`, `MMEMory:LOAD:PREFerences?` |  | Not available: Files on the meter over SCPI (-203) |
| `MMEMory:LOAD:STATe`, `MMEMory:LOAD:STATe?` |  | Not available: Files on the meter over SCPI (-203) |
| `MMEMory:MDIRectory`, `MMEMory:MDIRectory?` |  | Not available: Files on the meter over SCPI (-203) |
| `MMEMory:MOVE`, `MMEMory:MOVE?` |  | Not available: Files on the meter over SCPI (-203) |
| `MMEMory:RDIRectory`, `MMEMory:RDIRectory?` |  | Not available: Files on the meter over SCPI (-203) |
| `MMEMory:STATe:RECall:AUTO`, `MMEMory:STATe:RECall:AUTO?` |  | Not available: Files on the meter over SCPI (-203) |
| `MMEMory:STATe:RECall:SELect`, `MMEMory:STATe:RECall:SELect?` |  | Not available: Files on the meter over SCPI (-203) |
| `MMEMory:STATe:VALid`, `MMEMory:STATe:VALid?` |  | Not available: Files on the meter over SCPI (-203) |
| `MMEMory:STORe:DATA`, `MMEMory:STORe:DATA?` |  | Not available: Files on the meter over SCPI (-203) |
| `MMEMory:STORe:PREFerences`, `MMEMory:STORe:PREFerences?` |  | Not available: Files on the meter over SCPI (-203) |
| `MMEMory:STORe:STATe`, `MMEMory:STORe:STATe?` |  | Not available: Files on the meter over SCPI (-203) |
| `MMEMory:UPLoad`, `MMEMory:UPLoad?` |  | Not available: Files on the meter over SCPI (-203) |

#### OUTPut

| Command | Parameters | What it does |
|---|---|---|
| `OUTPut:TRIGger:SLOPe`, `OUTPut:TRIGger:SLOPe?` | `{POSitive\|NEGative}` | Not available: no VM Comp output (-241) |

#### R

| Command | Parameters | What it does |
|---|---|---|
| `R?` | `[<max_readings>]` | Takes up to so many of the oldest readings out of the memory, as a block |

#### READ

| Command | Parameters | What it does |
|---|---|---|
| `READ?` |  | INITiate, then FETCh? |

#### ROUTe

| Command | Parameters | What it does |
|---|---|---|
| `ROUTe:TERMinals?` |  | The input terminals: the front ones |

#### SAMPle

| Command | Parameters | What it does |
|---|---|---|
| `SAMPle:COUNt`, `SAMPle:COUNt?` | `{<count>\|MIN\|MAX\|DEF}` | Readings each trigger takes |
| `SAMPle:COUNt:PRETrigger`, `SAMPle:COUNt:PRETrigger?` |  | Not available: Pretrigger samples (-203) |
| `SAMPle:SOURce`, `SAMPle:SOURce?` | `{IMMediate\|TIMer}` | How readings after a trigger are paced: one after the other (a sample timer is not available) |
| `SAMPle:TIMer`, `SAMPle:TIMer?` |  | Not available: Sample timer (-203) |

#### SENSe

| Command | Parameters | What it does |
|---|---|---|
| `[SENSe:]CAPacitance:NULL:VALue`, `[SENSe:]CAPacitance:NULL:VALue?` | `{<value>\|MIN\|MAX\|DEF}` | The null value (null value auto off) |
| `[SENSe:]CAPacitance:NULL:VALue:AUTO`, `[SENSe:]CAPacitance:NULL:VALue:AUTO?` | `{OFF\|ON}` | The null value taken from the reading on show when the null goes on |
| `[SENSe:]CAPacitance:NULL[:STATe]`, `[SENSe:]CAPacitance:NULL[:STATe]?` | `{OFF\|ON}` | The function's null (REL): its value taken off every reading |
| `[SENSe:]CAPacitance:RANGe:AUTO`, `[SENSe:]CAPacitance:RANGe:AUTO?` | `{OFF\|ON\|ONCE}` | Autorange: on, off (the range it is on stays), or once |
| `[SENSe:]CAPacitance:RANGe[:UPPer]`, `[SENSe:]CAPacitance:RANGe[:UPPer]?` | `{<range>\|MIN\|MAX\|DEF}` | Fixed range (autorange off): the smallest range that holds the value |
| `[SENSe:]CAPacitance:SECondary`, `[SENSe:]CAPacitance:SECondary?` | `{"OFF"\|"CALCulate:DATA"}` | The secondary value DATA2? gives: the reading before the math, or the sensor's own value |
| `[SENSe:]CURRent:AC:BANDwidth`, `[SENSe:]CURRent:AC:BANDwidth?` | `{<filter>\|MIN\|MAX\|DEF}` | The AC filter: 20 Hz (a slower one is not available) |
| `[SENSe:]CURRent:AC:NULL:VALue`, `[SENSe:]CURRent:AC:NULL:VALue?` | `{<value>\|MIN\|MAX\|DEF}` | The null value (null value auto off) |
| `[SENSe:]CURRent:AC:NULL:VALue:AUTO`, `[SENSe:]CURRent:AC:NULL:VALue:AUTO?` | `{OFF\|ON}` | The null value taken from the reading on show when the null goes on |
| `[SENSe:]CURRent:AC:NULL[:STATe]`, `[SENSe:]CURRent:AC:NULL[:STATe]?` | `{OFF\|ON}` | The function's null (REL): its value taken off every reading |
| `[SENSe:]CURRent:AC:RANGe:AUTO`, `[SENSe:]CURRent:AC:RANGe:AUTO?` | `{OFF\|ON\|ONCE}` | Autorange: on, off (the range it is on stays), or once |
| `[SENSe:]CURRent:AC:RANGe[:UPPer]`, `[SENSe:]CURRent:AC:RANGe[:UPPer]?` | `{<range>\|MIN\|MAX\|DEF}` | Fixed range (autorange off): the smallest range that holds the value |
| `[SENSe:]CURRent:AC:SECondary`, `[SENSe:]CURRent:AC:SECondary?` | `{"OFF"\|"CALCulate:DATA"}` | The secondary value DATA2? gives: the reading before the math, or the sensor's own value |
| `[SENSe:]CURRent:AC:TERMinals`, `[SENSe:]CURRent:AC:TERMinals?` | `{3\|10}` | The current terminals: 10 selects the 10 A range, 3 the ranges up to 3 A |
| `[SENSe:]CURRent:SWITch:MODE`, `[SENSe:]CURRent:SWITch:MODE?` |  | Not available: Current switch mode (34465A/70A) (-203) |
| `[SENSe:]CURRent[:DC]:APERture`, `[SENSe:]CURRent[:DC]:APERture?` |  | Not available: Integration time in seconds (34465A/70A) (-203) |
| `[SENSe:]CURRent[:DC]:APERture:ENABled`, `[SENSe:]CURRent[:DC]:APERture:ENABled?` |  | Not available: Integration time in seconds (34465A/70A) (-203) |
| `[SENSe:]CURRent[:DC]:NPLCycles`, `[SENSe:]CURRent[:DC]:NPLCycles?` | `{<PLCs>\|MIN\|MAX\|DEF}` | Integration time in power-line cycles: 0.4, 5 or 20 (a value between rounds up) |
| `[SENSe:]CURRent[:DC]:NULL:VALue`, `[SENSe:]CURRent[:DC]:NULL:VALue?` | `{<value>\|MIN\|MAX\|DEF}` | The null value (null value auto off) |
| `[SENSe:]CURRent[:DC]:NULL:VALue:AUTO`, `[SENSe:]CURRent[:DC]:NULL:VALue:AUTO?` | `{OFF\|ON}` | The null value taken from the reading on show when the null goes on |
| `[SENSe:]CURRent[:DC]:NULL[:STATe]`, `[SENSe:]CURRent[:DC]:NULL[:STATe]?` | `{OFF\|ON}` | The function's null (REL): its value taken off every reading |
| `[SENSe:]CURRent[:DC]:RANGe:AUTO`, `[SENSe:]CURRent[:DC]:RANGe:AUTO?` | `{OFF\|ON\|ONCE}` | Autorange: on, off (the range it is on stays), or once |
| `[SENSe:]CURRent[:DC]:RANGe[:UPPer]`, `[SENSe:]CURRent[:DC]:RANGe[:UPPer]?` | `{<range>\|MIN\|MAX\|DEF}` | Fixed range (autorange off): the smallest range that holds the value |
| `[SENSe:]CURRent[:DC]:RESolution`, `[SENSe:]CURRent[:DC]:RESolution?` | `{<resolution>\|MIN\|MAX\|DEF}` | Resolution in the function's unit: sets the rate that reaches it on the range in use |
| `[SENSe:]CURRent[:DC]:SECondary`, `[SENSe:]CURRent[:DC]:SECondary?` | `{"OFF"\|"CALCulate:DATA"}` | The secondary value DATA2? gives: the reading before the math, or the sensor's own value |
| `[SENSe:]CURRent[:DC]:TERMinals`, `[SENSe:]CURRent[:DC]:TERMinals?` | `{3\|10}` | The current terminals: 10 selects the 10 A range, 3 the ranges up to 3 A |
| `[SENSe:]CURRent[:DC]:ZERO:AUTO`, `[SENSe:]CURRent[:DC]:ZERO:AUTO?` | `{OFF\|ON}` | Autozero: the converter's input chopper (shared by every function) |
| `[SENSe:]DATA2?` |  | The secondary value of the last reading |
| `[SENSe:]DATA2:CLEar[:IMMediate]` |  | Clears the secondary value |
| `[SENSe:]FREQuency:APERture`, `[SENSe:]FREQuency:APERture?` | `{<seconds>\|MIN\|MAX\|DEF}` | The counter's gate time: 25 ms, 100 ms or 400 ms (a value between rounds up) |
| `[SENSe:]FREQuency:NULL:VALue`, `[SENSe:]FREQuency:NULL:VALue?` | `{<value>\|MIN\|MAX\|DEF}` | The null value (null value auto off) |
| `[SENSe:]FREQuency:NULL:VALue:AUTO`, `[SENSe:]FREQuency:NULL:VALue:AUTO?` | `{OFF\|ON}` | The null value taken from the reading on show when the null goes on |
| `[SENSe:]FREQuency:NULL[:STATe]`, `[SENSe:]FREQuency:NULL[:STATe]?` | `{OFF\|ON}` | The function's null (REL): its value taken off every reading |
| `[SENSe:]FREQuency:RANGe:LOWer`, `[SENSe:]FREQuency:RANGe:LOWer?` | `{<freq>\|MIN\|MAX\|DEF}` | The lowest frequency expected (kept; the counter's gate decides what it reads) |
| `[SENSe:]FREQuency:SECondary`, `[SENSe:]FREQuency:SECondary?` | `{"OFF"\|"CALCulate:DATA"}` | The secondary value DATA2? gives: the reading before the math, or the sensor's own value |
| `[SENSe:]FREQuency:TIMeout:AUTO`, `[SENSe:]FREQuency:TIMeout:AUTO?` | `{OFF\|ON}` | Automatic timeout of a measurement without signal (kept) |
| `[SENSe:]FREQuency:VOLTage:RANGe:AUTO`, `[SENSe:]FREQuency:VOLTage:RANGe:AUTO?` | `{OFF\|ON\|ONCE}` | Autorange: on, off (the range it is on stays), or once |
| `[SENSe:]FREQuency:VOLTage:RANGe[:UPPer]`, `[SENSe:]FREQuency:VOLTage:RANGe[:UPPer]?` | `{<range>\|MIN\|MAX\|DEF}` | Fixed range (autorange off): the smallest range that holds the value |
| `[SENSe:]FRESistance:APERture`, `[SENSe:]FRESistance:APERture?` |  | Not available: Integration time in seconds (34465A/70A) (-203) |
| `[SENSe:]FRESistance:APERture:ENABled`, `[SENSe:]FRESistance:APERture:ENABled?` |  | Not available: Integration time in seconds (34465A/70A) (-203) |
| `[SENSe:]FRESistance:NPLCycles`, `[SENSe:]FRESistance:NPLCycles?` | `{<PLCs>\|MIN\|MAX\|DEF}` | Integration time in power-line cycles: 0.4, 5 or 20 (a value between rounds up) |
| `[SENSe:]FRESistance:NULL:VALue`, `[SENSe:]FRESistance:NULL:VALue?` | `{<value>\|MIN\|MAX\|DEF}` | The null value (null value auto off) |
| `[SENSe:]FRESistance:NULL:VALue:AUTO`, `[SENSe:]FRESistance:NULL:VALue:AUTO?` | `{OFF\|ON}` | The null value taken from the reading on show when the null goes on |
| `[SENSe:]FRESistance:NULL[:STATe]`, `[SENSe:]FRESistance:NULL[:STATe]?` | `{OFF\|ON}` | The function's null (REL): its value taken off every reading |
| `[SENSe:]FRESistance:OCOMpensated`, `[SENSe:]FRESistance:OCOMpensated?` |  | Not available: Offset-compensated ohms (-203) |
| `[SENSe:]FRESistance:POWer:LIMit[:STATe]`, `[SENSe:]FRESistance:POWer:LIMit[:STATe]?` |  | Not available: Low-power ohms (-203) |
| `[SENSe:]FRESistance:RANGe:AUTO`, `[SENSe:]FRESistance:RANGe:AUTO?` | `{OFF\|ON\|ONCE}` | Autorange: on, off (the range it is on stays), or once |
| `[SENSe:]FRESistance:RANGe[:UPPer]`, `[SENSe:]FRESistance:RANGe[:UPPer]?` | `{<range>\|MIN\|MAX\|DEF}` | Fixed range (autorange off): the smallest range that holds the value |
| `[SENSe:]FRESistance:RESolution`, `[SENSe:]FRESistance:RESolution?` | `{<resolution>\|MIN\|MAX\|DEF}` | Resolution in the function's unit: sets the rate that reaches it on the range in use |
| `[SENSe:]FRESistance:SECondary`, `[SENSe:]FRESistance:SECondary?` | `{"OFF"\|"CALCulate:DATA"}` | The secondary value DATA2? gives: the reading before the math, or the sensor's own value |
| `[SENSe:]FUNCtion[:ON]`, `[SENSe:]FUNCtion[:ON]?` | `"<function>"` | Selects the function by name ("VOLT:AC", "RES", ...), with its own range and settings |
| `[SENSe:]PERiod:APERture`, `[SENSe:]PERiod:APERture?` | `{<seconds>\|MIN\|MAX\|DEF}` | The counter's gate time: 25 ms, 100 ms or 400 ms (a value between rounds up) |
| `[SENSe:]PERiod:NULL:VALue`, `[SENSe:]PERiod:NULL:VALue?` | `{<value>\|MIN\|MAX\|DEF}` | The null value (null value auto off) |
| `[SENSe:]PERiod:NULL:VALue:AUTO`, `[SENSe:]PERiod:NULL:VALue:AUTO?` | `{OFF\|ON}` | The null value taken from the reading on show when the null goes on |
| `[SENSe:]PERiod:NULL[:STATe]`, `[SENSe:]PERiod:NULL[:STATe]?` | `{OFF\|ON}` | The function's null (REL): its value taken off every reading |
| `[SENSe:]PERiod:RANGe:LOWer`, `[SENSe:]PERiod:RANGe:LOWer?` | `{<freq>\|MIN\|MAX\|DEF}` | The lowest frequency expected (kept; the counter's gate decides what it reads) |
| `[SENSe:]PERiod:SECondary`, `[SENSe:]PERiod:SECondary?` | `{"OFF"\|"CALCulate:DATA"}` | The secondary value DATA2? gives: the reading before the math, or the sensor's own value |
| `[SENSe:]PERiod:TIMeout:AUTO`, `[SENSe:]PERiod:TIMeout:AUTO?` | `{OFF\|ON}` | Automatic timeout of a measurement without signal (kept) |
| `[SENSe:]PERiod:VOLTage:RANGe:AUTO`, `[SENSe:]PERiod:VOLTage:RANGe:AUTO?` | `{OFF\|ON\|ONCE}` | Autorange: on, off (the range it is on stays), or once |
| `[SENSe:]PERiod:VOLTage:RANGe[:UPPer]`, `[SENSe:]PERiod:VOLTage:RANGe[:UPPer]?` | `{<range>\|MIN\|MAX\|DEF}` | Fixed range (autorange off): the smallest range that holds the value |
| `[SENSe:]POWer:AC:NULL:VALue`, `[SENSe:]POWer:AC:NULL:VALue?` | `{<value>\|MIN\|MAX\|DEF}` | The null value (null value auto off) |
| `[SENSe:]POWer:AC:NULL:VALue:AUTO`, `[SENSe:]POWer:AC:NULL:VALue:AUTO?` | `{OFF\|ON}` | The null value taken from the reading on show when the null goes on |
| `[SENSe:]POWer:AC:NULL[:STATe]`, `[SENSe:]POWer:AC:NULL[:STATe]?` | `{OFF\|ON}` | The function's null (REL): its value taken off every reading |
| `[SENSe:]POWer:AC:RANGe:AUTO`, `[SENSe:]POWer:AC:RANGe:AUTO?` | `{OFF\|ON\|ONCE}` | Autorange: on, off (the range it is on stays), or once |
| `[SENSe:]POWer:AC:RANGe[:UPPer]`, `[SENSe:]POWer:AC:RANGe[:UPPer]?` | `{<range>\|MIN\|MAX\|DEF}` | Fixed range (autorange off): the smallest range that holds the value |
| `[SENSe:]POWer:AC:SECondary`, `[SENSe:]POWer:AC:SECondary?` | `{"OFF"\|"CALCulate:DATA"}` | The secondary value DATA2? gives: the reading before the math, or the sensor's own value |
| `[SENSe:]POWer[:DC]:NULL:VALue`, `[SENSe:]POWer[:DC]:NULL:VALue?` | `{<value>\|MIN\|MAX\|DEF}` | The null value (null value auto off) |
| `[SENSe:]POWer[:DC]:NULL:VALue:AUTO`, `[SENSe:]POWer[:DC]:NULL:VALue:AUTO?` | `{OFF\|ON}` | The null value taken from the reading on show when the null goes on |
| `[SENSe:]POWer[:DC]:NULL[:STATe]`, `[SENSe:]POWer[:DC]:NULL[:STATe]?` | `{OFF\|ON}` | The function's null (REL): its value taken off every reading |
| `[SENSe:]POWer[:DC]:RANGe:AUTO`, `[SENSe:]POWer[:DC]:RANGe:AUTO?` | `{OFF\|ON\|ONCE}` | Autorange: on, off (the range it is on stays), or once |
| `[SENSe:]POWer[:DC]:RANGe[:UPPer]`, `[SENSe:]POWer[:DC]:RANGe[:UPPer]?` | `{<range>\|MIN\|MAX\|DEF}` | Fixed range (autorange off): the smallest range that holds the value |
| `[SENSe:]POWer[:DC]:SECondary`, `[SENSe:]POWer[:DC]:SECondary?` | `{"OFF"\|"CALCulate:DATA"}` | The secondary value DATA2? gives: the reading before the math, or the sensor's own value |
| `[SENSe:]RESistance:APERture`, `[SENSe:]RESistance:APERture?` |  | Not available: Integration time in seconds (34465A/70A) (-203) |
| `[SENSe:]RESistance:APERture:ENABled`, `[SENSe:]RESistance:APERture:ENABled?` |  | Not available: Integration time in seconds (34465A/70A) (-203) |
| `[SENSe:]RESistance:NPLCycles`, `[SENSe:]RESistance:NPLCycles?` | `{<PLCs>\|MIN\|MAX\|DEF}` | Integration time in power-line cycles: 0.4, 5 or 20 (a value between rounds up) |
| `[SENSe:]RESistance:NULL:VALue`, `[SENSe:]RESistance:NULL:VALue?` | `{<value>\|MIN\|MAX\|DEF}` | The null value (null value auto off) |
| `[SENSe:]RESistance:NULL:VALue:AUTO`, `[SENSe:]RESistance:NULL:VALue:AUTO?` | `{OFF\|ON}` | The null value taken from the reading on show when the null goes on |
| `[SENSe:]RESistance:NULL[:STATe]`, `[SENSe:]RESistance:NULL[:STATe]?` | `{OFF\|ON}` | The function's null (REL): its value taken off every reading |
| `[SENSe:]RESistance:OCOMpensated`, `[SENSe:]RESistance:OCOMpensated?` |  | Not available: Offset-compensated ohms (-203) |
| `[SENSe:]RESistance:POWer:LIMit[:STATe]`, `[SENSe:]RESistance:POWer:LIMit[:STATe]?` |  | Not available: Low-power ohms (-203) |
| `[SENSe:]RESistance:RANGe:AUTO`, `[SENSe:]RESistance:RANGe:AUTO?` | `{OFF\|ON\|ONCE}` | Autorange: on, off (the range it is on stays), or once |
| `[SENSe:]RESistance:RANGe[:UPPer]`, `[SENSe:]RESistance:RANGe[:UPPer]?` | `{<range>\|MIN\|MAX\|DEF}` | Fixed range (autorange off): the smallest range that holds the value |
| `[SENSe:]RESistance:RESolution`, `[SENSe:]RESistance:RESolution?` | `{<resolution>\|MIN\|MAX\|DEF}` | Resolution in the function's unit: sets the rate that reaches it on the range in use |
| `[SENSe:]RESistance:SECondary`, `[SENSe:]RESistance:SECondary?` | `{"OFF"\|"CALCulate:DATA"}` | The secondary value DATA2? gives: the reading before the math, or the sensor's own value |
| `[SENSe:]RESistance:ZERO:AUTO`, `[SENSe:]RESistance:ZERO:AUTO?` | `{OFF\|ON}` | Autozero: the converter's input chopper (shared by every function) |
| `[SENSe:]TEMPerature:APERture`, `[SENSe:]TEMPerature:APERture?` |  | Not available: Integration time in seconds (34465A/70A) (-203) |
| `[SENSe:]TEMPerature:APERture:ENABled`, `[SENSe:]TEMPerature:APERture:ENABled?` |  | Not available: Integration time in seconds (34465A/70A) (-203) |
| `[SENSe:]TEMPerature:NPLCycles`, `[SENSe:]TEMPerature:NPLCycles?` | `{<PLCs>\|MIN\|MAX\|DEF}` | Integration time in power-line cycles: 0.4, 5 or 20 (a value between rounds up) |
| `[SENSe:]TEMPerature:NULL:VALue`, `[SENSe:]TEMPerature:NULL:VALue?` | `{<value>\|MIN\|MAX\|DEF}` | The null value (null value auto off) |
| `[SENSe:]TEMPerature:NULL:VALue:AUTO`, `[SENSe:]TEMPerature:NULL:VALue:AUTO?` | `{OFF\|ON}` | The null value taken from the reading on show when the null goes on |
| `[SENSe:]TEMPerature:NULL[:STATe]`, `[SENSe:]TEMPerature:NULL[:STATe]?` | `{OFF\|ON}` | The function's null (REL): its value taken off every reading |
| `[SENSe:]TEMPerature:SECondary`, `[SENSe:]TEMPerature:SECondary?` | `{"OFF"\|"CALCulate:DATA"\|"SENSe:DATA"}` | The secondary value DATA2? gives: the reading before the math, or the sensor's own value |
| `[SENSe:]TEMPerature:TRANsducer:FRTD:OCOMpensated`, `[SENSe:]TEMPerature:TRANsducer:FRTD:OCOMpensated?` |  | Not available: Offset-compensated RTD (-203) |
| `[SENSe:]TEMPerature:TRANsducer:FRTD:POWer:LIMit[:STATe]`, `[SENSe:]TEMPerature:TRANsducer:FRTD:POWer:LIMit[:STATe]?` |  | Not available: Low-power RTD (-203) |
| `[SENSe:]TEMPerature:TRANsducer:FRTD:RESistance[:REFerence]`, `[SENSe:]TEMPerature:TRANsducer:FRTD:RESistance[:REFerence]?` | `{<reference>\|MIN\|MAX\|DEF}` | The RTD's resistance at 0 C (R0) |
| `[SENSe:]TEMPerature:TRANsducer:FTHermistor:POWer:LIMit[:STATe]`, `[SENSe:]TEMPerature:TRANsducer:FTHermistor:POWer:LIMit[:STATe]?` |  | Not available: Low-power thermistor (-203) |
| `[SENSe:]TEMPerature:TRANsducer:RTD:OCOMpensated`, `[SENSe:]TEMPerature:TRANsducer:RTD:OCOMpensated?` |  | Not available: Offset-compensated RTD (-203) |
| `[SENSe:]TEMPerature:TRANsducer:RTD:POWer:LIMit[:STATe]`, `[SENSe:]TEMPerature:TRANsducer:RTD:POWer:LIMit[:STATe]?` |  | Not available: Low-power RTD (-203) |
| `[SENSe:]TEMPerature:TRANsducer:RTD:RESistance[:REFerence]`, `[SENSe:]TEMPerature:TRANsducer:RTD:RESistance[:REFerence]?` | `{<reference>\|MIN\|MAX\|DEF}` | The RTD's resistance at 0 C (R0) |
| `[SENSe:]TEMPerature:TRANsducer:TCouple:CHECk`, `[SENSe:]TEMPerature:TRANsducer:TCouple:CHECk?` |  | Not available: Thermocouple check (-203) |
| `[SENSe:]TEMPerature:TRANsducer:TCouple:RJUNction`, `[SENSe:]TEMPerature:TRANsducer:TCouple:RJUNction?` | `{<temperature>\|MIN\|MAX\|DEF}` | The fixed reference junction's temperature, in C whatever the unit (-20 to 80 C) |
| `[SENSe:]TEMPerature:TRANsducer:TCouple:RJUNction:OFFSet:ADJust`, `[SENSe:]TEMPerature:TRANsducer:TCouple:RJUNction:OFFSet:ADJust?` |  | Not available: Reference junction offset (-203) |
| `[SENSe:]TEMPerature:TRANsducer:TCouple:RJUNction:TYPE`, `[SENSe:]TEMPerature:TRANsducer:TCouple:RJUNction:TYPE?` | `{INTernal\|FIXed}` | The thermocouple's reference junction: the meter's own (the TMP275 beside the jacks) or a fixed temperature |
| `[SENSe:]TEMPerature:TRANsducer:TCouple:TYPE`, `[SENSe:]TEMPerature:TRANsducer:TCouple:TYPE?` | `{B\|E\|J\|K\|N\|R\|S\|T}` | The thermocouple type |
| `[SENSe:]TEMPerature:TRANsducer:THERmistor:POWer:LIMit[:STATe]`, `[SENSe:]TEMPerature:TRANsducer:THERmistor:POWer:LIMit[:STATe]?` |  | Not available: Low-power thermistor (-203) |
| `[SENSe:]TEMPerature:TRANsducer:TYPE`, `[SENSe:]TEMPerature:TRANsducer:TYPE?` | `{FRTD\|RTD\|FTHermistor\|THERmistor\|TCouple}` | The temperature sensor: an RTD or a thermistor on four wires (FRTD, FTHermistor) or two, or a thermocouple |
| `[SENSe:]TEMPerature:TRANsducer:USER:UNIT?` |  | The unit of a user's sensor's readings, as typed on the meter ("" while the type is not USER) |
| `[SENSe:]TEMPerature:ZERO:AUTO`, `[SENSe:]TEMPerature:ZERO:AUTO?` | `{OFF\|ON}` | Autozero: the converter's input chopper (shared by every function) |
| `[SENSe:]VOLTage:AC:BANDwidth`, `[SENSe:]VOLTage:AC:BANDwidth?` | `{<filter>\|MIN\|MAX\|DEF}` | The AC filter: 20 Hz (a slower one is not available) |
| `[SENSe:]VOLTage:AC:NULL:VALue`, `[SENSe:]VOLTage:AC:NULL:VALue?` | `{<value>\|MIN\|MAX\|DEF}` | The null value (null value auto off) |
| `[SENSe:]VOLTage:AC:NULL:VALue:AUTO`, `[SENSe:]VOLTage:AC:NULL:VALue:AUTO?` | `{OFF\|ON}` | The null value taken from the reading on show when the null goes on |
| `[SENSe:]VOLTage:AC:NULL[:STATe]`, `[SENSe:]VOLTage:AC:NULL[:STATe]?` | `{OFF\|ON}` | The function's null (REL): its value taken off every reading |
| `[SENSe:]VOLTage:AC:RANGe:AUTO`, `[SENSe:]VOLTage:AC:RANGe:AUTO?` | `{OFF\|ON\|ONCE}` | Autorange: on, off (the range it is on stays), or once |
| `[SENSe:]VOLTage:AC:RANGe[:UPPer]`, `[SENSe:]VOLTage:AC:RANGe[:UPPer]?` | `{<range>\|MIN\|MAX\|DEF}` | Fixed range (autorange off): the smallest range that holds the value |
| `[SENSe:]VOLTage:AC:SECondary`, `[SENSe:]VOLTage:AC:SECondary?` | `{"OFF"\|"CALCulate:DATA"}` | The secondary value DATA2? gives: the reading before the math, or the sensor's own value |
| `[SENSe:]VOLTage[:DC]:APERture`, `[SENSe:]VOLTage[:DC]:APERture?` |  | Not available: Integration time in seconds (34465A/70A) (-203) |
| `[SENSe:]VOLTage[:DC]:APERture:ENABled`, `[SENSe:]VOLTage[:DC]:APERture:ENABled?` |  | Not available: Integration time in seconds (34465A/70A) (-203) |
| `[SENSe:]VOLTage[:DC]:IMPedance:AUTO`, `[SENSe:]VOLTage[:DC]:IMPedance:AUTO?` | `{OFF\|ON}` | DC volts input impedance: ON is >10 GOhm on the 100 mV and 1 V ranges, OFF 10 MOhm |
| `[SENSe:]VOLTage[:DC]:NPLCycles`, `[SENSe:]VOLTage[:DC]:NPLCycles?` | `{<PLCs>\|MIN\|MAX\|DEF}` | Integration time in power-line cycles: 0.4, 5 or 20 (a value between rounds up) |
| `[SENSe:]VOLTage[:DC]:NULL:VALue`, `[SENSe:]VOLTage[:DC]:NULL:VALue?` | `{<value>\|MIN\|MAX\|DEF}` | The null value (null value auto off) |
| `[SENSe:]VOLTage[:DC]:NULL:VALue:AUTO`, `[SENSe:]VOLTage[:DC]:NULL:VALue:AUTO?` | `{OFF\|ON}` | The null value taken from the reading on show when the null goes on |
| `[SENSe:]VOLTage[:DC]:NULL[:STATe]`, `[SENSe:]VOLTage[:DC]:NULL[:STATe]?` | `{OFF\|ON}` | The function's null (REL): its value taken off every reading |
| `[SENSe:]VOLTage[:DC]:RANGe:AUTO`, `[SENSe:]VOLTage[:DC]:RANGe:AUTO?` | `{OFF\|ON\|ONCE}` | Autorange: on, off (the range it is on stays), or once |
| `[SENSe:]VOLTage[:DC]:RANGe[:UPPer]`, `[SENSe:]VOLTage[:DC]:RANGe[:UPPer]?` | `{<range>\|MIN\|MAX\|DEF}` | Fixed range (autorange off): the smallest range that holds the value |
| `[SENSe:]VOLTage[:DC]:RATio:SECondary`, `[SENSe:]VOLTage[:DC]:RATio:SECondary?` |  | Not available: DC voltage ratio (-203) |
| `[SENSe:]VOLTage[:DC]:RESolution`, `[SENSe:]VOLTage[:DC]:RESolution?` | `{<resolution>\|MIN\|MAX\|DEF}` | Resolution in the function's unit: sets the rate that reaches it on the range in use |
| `[SENSe:]VOLTage[:DC]:SECondary`, `[SENSe:]VOLTage[:DC]:SECondary?` | `{"OFF"\|"CALCulate:DATA"}` | The secondary value DATA2? gives: the reading before the math, or the sensor's own value |
| `[SENSe:]VOLTage[:DC]:ZERO:AUTO`, `[SENSe:]VOLTage[:DC]:ZERO:AUTO?` | `{OFF\|ON}` | Autozero: the converter's input chopper (shared by every function) |

#### STATus

| Command | Parameters | What it does |
|---|---|---|
| `STATus:OPERation:CONDition?` |  | The condition register: what holds now |
| `STATus:OPERation:ENABle`, `STATus:OPERation:ENABle?` | `<enable_value>` | Which events reach the Status Byte |
| `STATus:OPERation[:EVENt]?` |  | The event register, read and cleared |
| `STATus:PRESet` |  | Clears the questionable and operation enable registers |
| `STATus:QUEStionable:CONDition?` |  | The condition register: what holds now |
| `STATus:QUEStionable:ENABle`, `STATus:QUEStionable:ENABle?` | `<enable_value>` | Which events reach the Status Byte |
| `STATus:QUEStionable[:EVENt]?` |  | The event register, read and cleared |

#### SYSTem

| Command | Parameters | What it does |
|---|---|---|
| `SYSTem:ACALibration:DATE`, `SYSTem:ACALibration:DATE?` |  | Not available: Calibration over SCPI: the meter's Calibration page does it (-203) |
| `SYSTem:ACALibration:TEMPerature`, `SYSTem:ACALibration:TEMPerature?` |  | Not available: Calibration over SCPI: the meter's Calibration page does it (-203) |
| `SYSTem:ACALibration:TIME`, `SYSTem:ACALibration:TIME?` |  | Not available: Calibration over SCPI: the meter's Calibration page does it (-203) |
| `SYSTem:BEEPer:STATe`, `SYSTem:BEEPer:STATe?` | `{OFF\|ON}` | The beeper on or off |
| `SYSTem:BEEPer[:IMMediate]` |  | One beep |
| `SYSTem:CLICk:STATe`, `SYSTem:CLICk:STATe?` |  | Not available: Not on this meter (-203) |
| `SYSTem:COMMunicate:ENABle`, `SYSTem:COMMunicate:ENABle?` |  | Not available: Interfaces on and off over SCPI (-203) |
| `SYSTem:COMMunicate:GPIB:ADDRess`, `SYSTem:COMMunicate:GPIB:ADDRess?` |  | Not available: no GPIB interface (-241) |
| `SYSTem:COMMunicate:LAN:AUToip`, `SYSTem:COMMunicate:LAN:AUToip?` | `{OFF\|ON}` | Auto-IP: not used |
| `SYSTem:COMMunicate:LAN:CONTrol?` |  | The socket control port: none |
| `SYSTem:COMMunicate:LAN:DHCP`, `SYSTem:COMMunicate:LAN:DHCP?` | `{OFF\|ON}` | DHCP in use |
| `SYSTem:COMMunicate:LAN:DNS#`, `SYSTem:COMMunicate:LAN:DNS#?` |  | A DNS server |
| `SYSTem:COMMunicate:LAN:DOMain?` |  | The domain |
| `SYSTem:COMMunicate:LAN:GATeway`, `SYSTem:COMMunicate:LAN:GATeway?` |  | The default gateway |
| `SYSTem:COMMunicate:LAN:HOSTname`, `SYSTem:COMMunicate:LAN:HOSTname?` |  | The host name |
| `SYSTem:COMMunicate:LAN:IPADdress`, `SYSTem:COMMunicate:LAN:IPADdress?` |  | The IP address |
| `SYSTem:COMMunicate:LAN:MAC?` |  | The MAC address |
| `SYSTem:COMMunicate:LAN:SMASk`, `SYSTem:COMMunicate:LAN:SMASk?` |  | The subnet mask |
| `SYSTem:COMMunicate:LAN:TELNet:PROMpt`, `SYSTem:COMMunicate:LAN:TELNet:PROMpt?` |  | Not available: LAN settings over SCPI: the meter's Network page sets them (-203) |
| `SYSTem:COMMunicate:LAN:TELNet:WMESsage`, `SYSTem:COMMunicate:LAN:TELNet:WMESsage?` |  | Not available: LAN settings over SCPI: the meter's Network page sets them (-203) |
| `SYSTem:COMMunicate:LAN:UPDate`, `SYSTem:COMMunicate:LAN:UPDate?` |  | Not available: LAN settings over SCPI: the meter's Network page sets them (-203) |
| `SYSTem:COMMunicate:LAN:WINS#`, `SYSTem:COMMunicate:LAN:WINS#?` |  | A WINS server: none |
| `SYSTem:DATE`, `SYSTem:DATE?` | `<year>,<month>,<day>` | The meter's date |
| `SYSTem:ERRor[:NEXT]?` |  | The oldest error of this session, taken off its queue |
| `SYSTem:HELP?` |  | Every command, a line each |
| `SYSTem:IDENtify`, `SYSTem:IDENtify?` | `{DEFault\|HP34401A}` | What *IDN? names: the meter, or an HP 34401A for programs that check for one |
| `SYSTem:LABel`, `SYSTem:LABel?` |  | Not available: Not on this meter (-203) |
| `SYSTem:LFRequency?` |  | The mains frequency, Hz |
| `SYSTem:LICense:CATalog`, `SYSTem:LICense:CATalog?` |  | Not available: Not on this meter (-203) |
| `SYSTem:LICense:DELete`, `SYSTem:LICense:DELete?` |  | Not available: Not on this meter (-203) |
| `SYSTem:LICense:DELete:ALL`, `SYSTem:LICense:DELete:ALL?` |  | Not available: Not on this meter (-203) |
| `SYSTem:LICense:DESCription`, `SYSTem:LICense:DESCription?` |  | Not available: Not on this meter (-203) |
| `SYSTem:LICense:ERRor`, `SYSTem:LICense:ERRor?` |  | Not available: Not on this meter (-203) |
| `SYSTem:LICense:ERRor:COUNt`, `SYSTem:LICense:ERRor:COUNt?` |  | Not available: Not on this meter (-203) |
| `SYSTem:LICense:INSTall`, `SYSTem:LICense:INSTall?` |  | Not available: Not on this meter (-203) |
| `SYSTem:LOCal` |  | Hands the meter back to its front panel |
| `SYSTem:LOCK:NAME?` |  | This session's interface: LAN |
| `SYSTem:LOCK:OWNer?` |  | Who holds the lock: LAN or NONE |
| `SYSTem:LOCK:RELease` |  | Gives one lock request back |
| `SYSTem:LOCK:REQuest?` |  | Asks for the lock: 1 when granted |
| `SYSTem:PRESet` |  | As *RST |
| `SYSTem:SECurity:COUNt`, `SYSTem:SECurity:COUNt?` |  | Not available: Not on this meter (-203) |
| `SYSTem:SECurity:IMMediate`, `SYSTem:SECurity:IMMediate?` |  | Not available: Not on this meter (-203) |
| `SYSTem:TEMPerature?` |  | The converter chip's temperature, C: probed between two readings |
| `SYSTem:TIME`, `SYSTem:TIME?` | `<hour>,<minute>,<second>` | The meter's time |
| `SYSTem:UPTime?` |  | Days, hours, minutes and seconds since the meter started |
| `SYSTem:USB:HOST:ENABle`, `SYSTem:USB:HOST:ENABle?` |  | Not available: Not on this meter (-203) |
| `SYSTem:VERSion?` |  | The SCPI version the language follows |
| `SYSTem:WMESsage`, `SYSTem:WMESsage?` |  | Not available: Not on this meter (-203) |

#### TEST

| Command | Parameters | What it does |
|---|---|---|
| `TEST:ALL?` |  | Self-test, as *TST? |

#### TRIGger

| Command | Parameters | What it does |
|---|---|---|
| `TRIGger:COUNt`, `TRIGger:COUNt?` | `{<count>\|MIN\|MAX\|DEF\|INFinity}` | Triggers an acquisition takes (INFinity: until ABORt) |
| `TRIGger:DELay`, `TRIGger:DELay?` | `{<seconds>\|MIN\|MAX\|DEF}` | Delay from a trigger to its first reading (automatic delay off) |
| `TRIGger:DELay:AUTO`, `TRIGger:DELay:AUTO?` | `{OFF\|ON}` | Automatic trigger delay: the meter settles a change on its own |
| `TRIGger:LEVel`, `TRIGger:LEVel?` |  | Not available: Level trigger (-203) |
| `TRIGger:SLOPe`, `TRIGger:SLOPe?` | `{POSitive\|NEGative}` | The edge of an external trigger (kept: the meter has no trigger input) |
| `TRIGger:SOURce`, `TRIGger:SOURce?` | `{IMMediate\|BUS\|EXTernal}` | Where a trigger comes from: at once, or *TRG |

#### UNIT

| Command | Parameters | What it does |
|---|---|---|
| `UNIT:TEMPerature`, `UNIT:TEMPerature?` | `{C\|F\|K}` | The temperature unit, of the readings and the screen |

### HP 34401A

126 commands.

#### IEEE 488.2 common commands

| Command | Parameters | What it does |
|---|---|---|
| `*CLS` |  | Clears the event registers and the error queue |
| `*ESE`, `*ESE?` | `<enable_value>` | Which standard events reach the Status Byte |
| `*ESR?` |  | The Standard Event Status Register, read and cleared |
| `*IDN?` |  | Maker, model, serial number, firmware |
| `*OPC`, `*OPC?` |  | Operation complete: sets the event bit (*OPC) or answers 1 (*OPC?) when the acquisition is done |
| `*PSC`, `*PSC?` | `{0\|1}` | Power-on status clear |
| `*RST` |  | Factory reset of the measurement settings |
| `*SRE`, `*SRE?` | `<enable_value>` | Which Status Byte bits request service |
| `*STB?` |  | The Status Byte |
| `*TRG` |  | A bus trigger (TRIGger:SOURce BUS) |
| `*TST?` |  | Self-test: +0 when the front end answers |
| `*WAI` |  | Waits until the acquisition is done |

#### ABORt

| Command | Parameters | What it does |
|---|---|---|
| `ABORt` |  | Stops the acquisition; the trigger system idles |

#### CALCulate

| Command | Parameters | What it does |
|---|---|---|
| `CALCulate:AVERage:AVERage?` |  | The mean |
| `CALCulate:AVERage:COUNt?` |  | Readings counted |
| `CALCulate:AVERage:MAXimum?` |  | The largest reading |
| `CALCulate:AVERage:MINimum?` |  | The smallest reading |
| `CALCulate:DB:REFerence`, `CALCulate:DB:REFerence?` | `{<value>\|MIN\|MAX}` | dB's reference, in dBm |
| `CALCulate:DBM:REFerence`, `CALCulate:DBM:REFerence?` | `{<value>\|MIN\|MAX}` | The reference resistance of dBm, ohm |
| `CALCulate:FUNCtion`, `CALCulate:FUNCtion?` | `{NULL\|DB\|DBM\|AVERage\|LIMit}` | The math function CALCulate:STATe turns on |
| `CALCulate:LIMit:LOWer`, `CALCulate:LIMit:LOWer?` | `{<value>\|MIN\|MAX}` | The lower limit |
| `CALCulate:LIMit:UPPer`, `CALCulate:LIMit:UPPer?` | `{<value>\|MIN\|MAX}` | The upper limit |
| `CALCulate:NULL:OFFSet`, `CALCulate:NULL:OFFSet?` | `{<value>\|MIN\|MAX}` | The null's offset |
| `CALCulate:STATe`, `CALCulate:STATe?` | `{OFF\|ON}` | The math function on or off |

#### CALibration

| Command | Parameters | What it does |
|---|---|---|
| `CALibration`, `CALibration?` |  | Not available: Calibration over SCPI: the meter's Calibration page does it (-203) |
| `CALibration:COUNt`, `CALibration:COUNt?` |  | Not available: Calibration over SCPI: the meter's Calibration page does it (-203) |
| `CALibration:SECure:CODE`, `CALibration:SECure:CODE?` |  | Not available: Calibration over SCPI: the meter's Calibration page does it (-203) |
| `CALibration:SECure:STATe`, `CALibration:SECure:STATe?` |  | Not available: Calibration over SCPI: the meter's Calibration page does it (-203) |
| `CALibration:STRing`, `CALibration:STRing?` |  | Not available: Calibration over SCPI: the meter's Calibration page does it (-203) |
| `CALibration:VALue`, `CALibration:VALue?` |  | Not available: Calibration over SCPI: the meter's Calibration page does it (-203) |

#### CONFigure

| Command | Parameters | What it does |
|---|---|---|
| `CONFigure?` |  | The function, range and resolution set up: "VOLT +1.00000000E+01,+1.00000000E-04" |
| `CONFigure:CAPacitance` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | Sets up a measurement: the function, range and resolution; one reading per READ?, the math off |
| `CONFigure:CONTinuity` |  | Sets up a measurement: the function, range and resolution; one reading per READ?, the math off |
| `CONFigure:CURRent:AC` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | Sets up a measurement: the function, range and resolution; one reading per READ?, the math off |
| `CONFigure:CURRent[:DC]` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | Sets up a measurement: the function, range and resolution; one reading per READ?, the math off |
| `CONFigure:DC` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | Sets up a measurement: the function, range and resolution; one reading per READ?, the math off |
| `CONFigure:DIODe` |  | Sets up a measurement: the function, range and resolution; one reading per READ?, the math off |
| `CONFigure:FREQuency` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | Sets up a measurement: the function, range and resolution; one reading per READ?, the math off |
| `CONFigure:FRESistance` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | Sets up a measurement: the function, range and resolution; one reading per READ?, the math off |
| `CONFigure:PERiod` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | Sets up a measurement: the function, range and resolution; one reading per READ?, the math off |
| `CONFigure:POWer:AC` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | Sets up a measurement: the function, range and resolution; one reading per READ?, the math off |
| `CONFigure:POWer[:DC]` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | Sets up a measurement: the function, range and resolution; one reading per READ?, the math off |
| `CONFigure:RESistance` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | Sets up a measurement: the function, range and resolution; one reading per READ?, the math off |
| `CONFigure:TEMPerature` | `[{FRTD\|RTD\|FTHermistor\|THERmistor\|TCouple\|DEF}[,{<type>\|DEF}[,1[,{<resolution>\|DEF}]]]]` | Sets up a measurement: the function, range and resolution; one reading per READ?, the math off |
| `CONFigure:VOLTage[:DC]` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | Sets up a measurement: the function, range and resolution; one reading per READ?, the math off |
| `CONFigure:[VOLTage]:AC` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | Sets up a measurement: the function, range and resolution; one reading per READ?, the math off |

#### CONFigure[

| Command | Parameters | What it does |
|---|---|---|
| `CONFigure[:VOLTage][:DC]:RATio`, `CONFigure[:VOLTage][:DC]:RATio?` |  | Not available: DC voltage ratio (the meter has no reference input) (-203) |

#### DATA

| Command | Parameters | What it does |
|---|---|---|
| `DATA:FEED`, `DATA:FEED?` | `RDG_STORE,{"CALCulate"\|""}` | Readings to the memory or not (kept; the memory takes them) |
| `DATA:POINts?` |  | Readings in the memory |

#### DISPlay

| Command | Parameters | What it does |
|---|---|---|
| `DISPlay:TEXT:CLEar`, `DISPlay:TEXT:CLEar?` |  | Not available: Display text (-203) |
| `DISPlay:TEXT[:DATA]`, `DISPlay:TEXT[:DATA]?` |  | Not available: Display text (-203) |

#### DISPlay[

| Command | Parameters | What it does |
|---|---|---|
| `DISPlay[:STATe]`, `DISPlay[:STATe]?` | `{OFF\|ON}` | The read-out shown or blanked |

#### FETCh

| Command | Parameters | What it does |
|---|---|---|
| `FETCh?` |  | The readings of the last acquisition, when it is done |

#### INITiate[

| Command | Parameters | What it does |
|---|---|---|
| `INITiate[:IMMediate]` |  | Starts an acquisition into the reading memory: trigger count x sample count readings |

#### INPut

| Command | Parameters | What it does |
|---|---|---|
| `INPut:IMPedance:AUTO`, `INPut:IMPedance:AUTO?` | `{OFF\|ON}` | DC volts input impedance: ON is >10 GOhm on the 100 mV and 1 V ranges |

#### MEASure

| Command | Parameters | What it does |
|---|---|---|
| `MEASure:CAPacitance?` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | CONFigure, then READ? |
| `MEASure:CONTinuity?` |  | CONFigure, then READ? |
| `MEASure:CURRent:AC?` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | CONFigure, then READ? |
| `MEASure:CURRent[:DC]?` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | CONFigure, then READ? |
| `MEASure:DC?` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | CONFigure, then READ? |
| `MEASure:DIODe?` |  | CONFigure, then READ? |
| `MEASure:FREQuency?` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | CONFigure, then READ? |
| `MEASure:FRESistance?` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | CONFigure, then READ? |
| `MEASure:PERiod?` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | CONFigure, then READ? |
| `MEASure:POWer:AC?` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | CONFigure, then READ? |
| `MEASure:POWer[:DC]?` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | CONFigure, then READ? |
| `MEASure:RESistance?` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | CONFigure, then READ? |
| `MEASure:TEMPerature?` | `[{FRTD\|RTD\|FTHermistor\|THERmistor\|TCouple\|DEF}[,{<type>\|DEF}[,1[,{<resolution>\|DEF}]]]]` | CONFigure, then READ? |
| `MEASure:VOLTage[:DC]?` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | CONFigure, then READ? |
| `MEASure:[VOLTage]:AC?` | `[{<range>\|AUTO\|MIN\|MAX\|DEF}[,{<resolution>\|MIN\|MAX\|DEF}]]` | CONFigure, then READ? |

#### MEASure[

| Command | Parameters | What it does |
|---|---|---|
| `MEASure[:VOLTage][:DC]:RATio`, `MEASure[:VOLTage][:DC]:RATio?` |  | Not available: DC voltage ratio (the meter has no reference input) (-203) |

#### READ

| Command | Parameters | What it does |
|---|---|---|
| `READ?` |  | INITiate, then FETCh? |

#### ROUTe

| Command | Parameters | What it does |
|---|---|---|
| `ROUTe:TERMinals?` |  | The input terminals: the front ones |

#### SAMPle

| Command | Parameters | What it does |
|---|---|---|
| `SAMPle:COUNt`, `SAMPle:COUNt?` | `{<count>\|MIN\|MAX\|DEF}` | Readings each trigger takes |

#### SENSe

| Command | Parameters | What it does |
|---|---|---|
| `[SENSe:]CAPacitance:RANGe:AUTO`, `[SENSe:]CAPacitance:RANGe:AUTO?` | `{OFF\|ON\|ONCE}` | Autorange: on, off (the range it is on stays), or once |
| `[SENSe:]CAPacitance:RANGe[:UPPer]`, `[SENSe:]CAPacitance:RANGe[:UPPer]?` | `{<range>\|MIN\|MAX\|DEF}` | Fixed range (autorange off): the smallest range that holds the value |
| `[SENSe:]CURRent:AC:RANGe:AUTO`, `[SENSe:]CURRent:AC:RANGe:AUTO?` | `{OFF\|ON\|ONCE}` | Autorange: on, off (the range it is on stays), or once |
| `[SENSe:]CURRent:AC:RANGe[:UPPer]`, `[SENSe:]CURRent:AC:RANGe[:UPPer]?` | `{<range>\|MIN\|MAX\|DEF}` | Fixed range (autorange off): the smallest range that holds the value |
| `[SENSe:]CURRent:AC:RESolution`, `[SENSe:]CURRent:AC:RESolution?` | `{<resolution>\|MIN\|MAX\|DEF}` | Resolution in the function's unit: sets the rate that reaches it on the range in use |
| `[SENSe:]CURRent[:DC]:NPLCycles`, `[SENSe:]CURRent[:DC]:NPLCycles?` | `{<PLCs>\|MIN\|MAX\|DEF}` | Integration time in power-line cycles: 0.4, 5 or 20 (a value between rounds up) |
| `[SENSe:]CURRent[:DC]:RANGe:AUTO`, `[SENSe:]CURRent[:DC]:RANGe:AUTO?` | `{OFF\|ON\|ONCE}` | Autorange: on, off (the range it is on stays), or once |
| `[SENSe:]CURRent[:DC]:RANGe[:UPPer]`, `[SENSe:]CURRent[:DC]:RANGe[:UPPer]?` | `{<range>\|MIN\|MAX\|DEF}` | Fixed range (autorange off): the smallest range that holds the value |
| `[SENSe:]CURRent[:DC]:RESolution`, `[SENSe:]CURRent[:DC]:RESolution?` | `{<resolution>\|MIN\|MAX\|DEF}` | Resolution in the function's unit: sets the rate that reaches it on the range in use |
| `[SENSe:]DETector:BANDwidth`, `[SENSe:]DETector:BANDwidth?` | `{3\|20\|200\|MIN\|MAX}` | The AC filter: 20 Hz (a slower one is not available) |
| `[SENSe:]FREQuency:APERture`, `[SENSe:]FREQuency:APERture?` | `{<seconds>\|MIN\|MAX\|DEF}` | The counter's gate time: 25 ms, 100 ms or 400 ms (a value between rounds up) |
| `[SENSe:]FREQuency:VOLTage:RANGe:AUTO`, `[SENSe:]FREQuency:VOLTage:RANGe:AUTO?` | `{OFF\|ON\|ONCE}` | Autorange: on, off (the range it is on stays), or once |
| `[SENSe:]FREQuency:VOLTage:RANGe[:UPPer]`, `[SENSe:]FREQuency:VOLTage:RANGe[:UPPer]?` | `{<range>\|MIN\|MAX\|DEF}` | Fixed range (autorange off): the smallest range that holds the value |
| `[SENSe:]FRESistance:NPLCycles`, `[SENSe:]FRESistance:NPLCycles?` | `{<PLCs>\|MIN\|MAX\|DEF}` | Integration time in power-line cycles: 0.4, 5 or 20 (a value between rounds up) |
| `[SENSe:]FRESistance:RANGe:AUTO`, `[SENSe:]FRESistance:RANGe:AUTO?` | `{OFF\|ON\|ONCE}` | Autorange: on, off (the range it is on stays), or once |
| `[SENSe:]FRESistance:RANGe[:UPPer]`, `[SENSe:]FRESistance:RANGe[:UPPer]?` | `{<range>\|MIN\|MAX\|DEF}` | Fixed range (autorange off): the smallest range that holds the value |
| `[SENSe:]FRESistance:RESolution`, `[SENSe:]FRESistance:RESolution?` | `{<resolution>\|MIN\|MAX\|DEF}` | Resolution in the function's unit: sets the rate that reaches it on the range in use |
| `[SENSe:]FUNCtion`, `[SENSe:]FUNCtion?` | `"<function>"` | Selects the function by name ("VOLT:AC", "RES", ...), with its own range and settings |
| `[SENSe:]PERiod:APERture`, `[SENSe:]PERiod:APERture?` | `{<seconds>\|MIN\|MAX\|DEF}` | The counter's gate time: 25 ms, 100 ms or 400 ms (a value between rounds up) |
| `[SENSe:]PERiod:VOLTage:RANGe:AUTO`, `[SENSe:]PERiod:VOLTage:RANGe:AUTO?` | `{OFF\|ON\|ONCE}` | Autorange: on, off (the range it is on stays), or once |
| `[SENSe:]PERiod:VOLTage:RANGe[:UPPer]`, `[SENSe:]PERiod:VOLTage:RANGe[:UPPer]?` | `{<range>\|MIN\|MAX\|DEF}` | Fixed range (autorange off): the smallest range that holds the value |
| `[SENSe:]POWer:AC:RANGe:AUTO`, `[SENSe:]POWer:AC:RANGe:AUTO?` | `{OFF\|ON\|ONCE}` | Autorange: on, off (the range it is on stays), or once |
| `[SENSe:]POWer:AC:RANGe[:UPPer]`, `[SENSe:]POWer:AC:RANGe[:UPPer]?` | `{<range>\|MIN\|MAX\|DEF}` | Fixed range (autorange off): the smallest range that holds the value |
| `[SENSe:]POWer[:DC]:RANGe:AUTO`, `[SENSe:]POWer[:DC]:RANGe:AUTO?` | `{OFF\|ON\|ONCE}` | Autorange: on, off (the range it is on stays), or once |
| `[SENSe:]POWer[:DC]:RANGe[:UPPer]`, `[SENSe:]POWer[:DC]:RANGe[:UPPer]?` | `{<range>\|MIN\|MAX\|DEF}` | Fixed range (autorange off): the smallest range that holds the value |
| `[SENSe:]RESistance:NPLCycles`, `[SENSe:]RESistance:NPLCycles?` | `{<PLCs>\|MIN\|MAX\|DEF}` | Integration time in power-line cycles: 0.4, 5 or 20 (a value between rounds up) |
| `[SENSe:]RESistance:RANGe:AUTO`, `[SENSe:]RESistance:RANGe:AUTO?` | `{OFF\|ON\|ONCE}` | Autorange: on, off (the range it is on stays), or once |
| `[SENSe:]RESistance:RANGe[:UPPer]`, `[SENSe:]RESistance:RANGe[:UPPer]?` | `{<range>\|MIN\|MAX\|DEF}` | Fixed range (autorange off): the smallest range that holds the value |
| `[SENSe:]RESistance:RESolution`, `[SENSe:]RESistance:RESolution?` | `{<resolution>\|MIN\|MAX\|DEF}` | Resolution in the function's unit: sets the rate that reaches it on the range in use |
| `[SENSe:]VOLTage:AC:RANGe:AUTO`, `[SENSe:]VOLTage:AC:RANGe:AUTO?` | `{OFF\|ON\|ONCE}` | Autorange: on, off (the range it is on stays), or once |
| `[SENSe:]VOLTage:AC:RANGe[:UPPer]`, `[SENSe:]VOLTage:AC:RANGe[:UPPer]?` | `{<range>\|MIN\|MAX\|DEF}` | Fixed range (autorange off): the smallest range that holds the value |
| `[SENSe:]VOLTage:AC:RESolution`, `[SENSe:]VOLTage:AC:RESolution?` | `{<resolution>\|MIN\|MAX\|DEF}` | Resolution in the function's unit: sets the rate that reaches it on the range in use |
| `[SENSe:]VOLTage[:DC]:NPLCycles`, `[SENSe:]VOLTage[:DC]:NPLCycles?` | `{<PLCs>\|MIN\|MAX\|DEF}` | Integration time in power-line cycles: 0.4, 5 or 20 (a value between rounds up) |
| `[SENSe:]VOLTage[:DC]:RANGe:AUTO`, `[SENSe:]VOLTage[:DC]:RANGe:AUTO?` | `{OFF\|ON\|ONCE}` | Autorange: on, off (the range it is on stays), or once |
| `[SENSe:]VOLTage[:DC]:RANGe[:UPPer]`, `[SENSe:]VOLTage[:DC]:RANGe[:UPPer]?` | `{<range>\|MIN\|MAX\|DEF}` | Fixed range (autorange off): the smallest range that holds the value |
| `[SENSe:]VOLTage[:DC]:RESolution`, `[SENSe:]VOLTage[:DC]:RESolution?` | `{<resolution>\|MIN\|MAX\|DEF}` | Resolution in the function's unit: sets the rate that reaches it on the range in use |
| `[SENSe:]ZERO:AUTO`, `[SENSe:]ZERO:AUTO?` | `{OFF\|ON}` | Autozero: the converter's input chopper |

#### STATus

| Command | Parameters | What it does |
|---|---|---|
| `STATus:PRESet` |  | Clears the questionable and operation enable registers |
| `STATus:QUEStionable:CONDition?` |  | The condition register: what holds now |
| `STATus:QUEStionable:ENABle`, `STATus:QUEStionable:ENABle?` | `<enable_value>` | Which events reach the Status Byte |
| `STATus:QUEStionable[:EVENt]?` |  | The event register, read and cleared |

#### SYSTem

| Command | Parameters | What it does |
|---|---|---|
| `SYSTem:BEEPer:STATe`, `SYSTem:BEEPer:STATe?` | `{OFF\|ON}` | The beeper on or off |
| `SYSTem:BEEPer[:IMMediate]` |  | One beep |
| `SYSTem:ERRor[:NEXT]?` |  | The oldest error of this session, taken off its queue |
| `SYSTem:LOCal` |  | Hands the meter back to its front panel |
| `SYSTem:REMote` |  | The meter under the program, LOCAL on the panel still |
| `SYSTem:RWLock` |  | The meter under the program, LOCAL locked out |
| `SYSTem:VERSion?` |  | The SCPI version the language follows |

#### TRIGger

| Command | Parameters | What it does |
|---|---|---|
| `TRIGger:COUNt`, `TRIGger:COUNt?` | `{<count>\|MIN\|MAX\|DEF\|INFinity}` | Triggers an acquisition takes (INFinity: until ABORt) |
| `TRIGger:DELay`, `TRIGger:DELay?` | `{<seconds>\|MIN\|MAX\|DEF}` | Delay from a trigger to its first reading (automatic delay off) |
| `TRIGger:DELay:AUTO`, `TRIGger:DELay:AUTO?` | `{OFF\|ON}` | Automatic trigger delay: the meter settles a change on its own |
| `TRIGger:SOURce`, `TRIGger:SOURce?` | `{IMMediate\|BUS\|EXTernal}` | Where a trigger comes from: at once, or *TRG |

<!-- end of the generated reference -->
