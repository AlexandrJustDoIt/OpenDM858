// SPDX-License-Identifier: GPL-2.0-only
/*
 * Rigol DM858 stock-compatible /dev/ord_gpio_ctl (beeper subset) for mainline.
 *
 * Stock userspace (blueDamsel, ordinary_io_ctl.ko on 3.10.65) controls the
 * continuity/utility beeper via ioctls on /dev/ord_gpio_ctl. This driver
 * implements the beeper-related subset on mainline 6.12 using the R40 PWM
 * controller (channel provided via DT, typically PWM6 on PB9):
 *   0x40047804 - beeper state set (enable flag; 0 also disables output)
 *   0x80047805 - beeper state get
 *   0x40047808 - beeper switch on/off (gated by state flag)
 *   0x7807     - beeper test pulse (100 ms, gated by state flag)
 *   0x40047809 - beeper frequency in Hz (OpenDM858's own: tunes; 0 = the stock 2 kHz), applied at once while it
 *                sounds; the duty keeps the stock's 90 %
 *
 * Other stock ioctls in the 0x78 ('x') magic family are accepted as no-ops;
 * unknown ioctls return -ENOTTY. Extend as needed when more ord_gpio_ctl
 * functionality is reverse-engineered.
 */

#include <linux/delay.h>
#include <linux/fs.h>
#include <linux/math64.h>
#include <linux/miscdevice.h>
#include <linux/module.h>
#include <linux/mutex.h>
#include <linux/of.h>
#include <linux/platform_device.h>
#include <linux/pwm.h>
#include <linux/uaccess.h>

#define ORD_GPIO_IOC_MAGIC		0x78

/* Stock ioctl encodings (beeper subset). */
#define ORD_GPIO_IOC_BEEPER_STATE_SET	0x40047804u /* _IOW('x', 4, int) */
#define ORD_GPIO_IOC_BEEPER_STATE_GET	0x80047805u /* _IOR('x', 5, int) */
#define ORD_GPIO_IOC_BEEPER_SWITCH	0x40047808u /* _IOW('x', 8, int) */
#define ORD_GPIO_IOC_BEEPER_TEST	0x7807u      /* _IO('x', 7) */
#define ORD_GPIO_IOC_BEEPER_FREQ	0x40047809u /* _IOW('x', 9, int): OpenDM858, Hz */

#define ORD_BEEPER_PERIOD_NS		500000
#define ORD_BEEPER_DUTY_NS		450000
#define ORD_BEEPER_TEST_MS		100

struct ord_gpio_ctl {
	struct pwm_device *pwm;
	struct mutex lock;
	bool state_enabled;
	/* the tone: its period, and whether it sounds now */
	u64 period_ns;
	bool on;
};

static struct ord_gpio_ctl *ord_gpio_ctl_dev;

static int ord_beeper_apply(struct ord_gpio_ctl *ctl, bool on)
{
	u64 period = ctl->period_ns ? ctl->period_ns : ORD_BEEPER_PERIOD_NS;
	struct pwm_state st = {
		.period = period,
		/* the stock's 450/500 ns duty at any period */
		.duty_cycle = on ? div_u64(period * ORD_BEEPER_DUTY_NS, ORD_BEEPER_PERIOD_NS) : 0,
		.enabled = on,
		.polarity = PWM_POLARITY_NORMAL,
	};

	ctl->on = on;
	return pwm_apply_might_sleep(ctl->pwm, &st);
}

static long ord_gpio_ctl_ioctl(struct file *file, unsigned int cmd, unsigned long arg)
{
	struct ord_gpio_ctl *ctl = ord_gpio_ctl_dev;
	int val = 0;
	bool on;

	if (!ctl)
		return -ENODEV;

	switch (cmd) {
	case ORD_GPIO_IOC_BEEPER_STATE_SET:
		on = !!arg;
		mutex_lock(&ctl->lock);
		ctl->state_enabled = on;
		if (!on)
			ord_beeper_apply(ctl, false);
		mutex_unlock(&ctl->lock);
		return 0;

	case ORD_GPIO_IOC_BEEPER_STATE_GET:
		mutex_lock(&ctl->lock);
		val = ctl->state_enabled ? 1 : 0;
		mutex_unlock(&ctl->lock);
		if (copy_to_user((int __user *)arg, &val, sizeof(val)))
			return -EFAULT;
		return 0;

	case ORD_GPIO_IOC_BEEPER_SWITCH:
		on = !!arg;
		mutex_lock(&ctl->lock);
		if (ctl->state_enabled)
			ord_beeper_apply(ctl, on);
		mutex_unlock(&ctl->lock);
		return 0;

	case ORD_GPIO_IOC_BEEPER_TEST:
		mutex_lock(&ctl->lock);
		if (!ctl->state_enabled) {
			mutex_unlock(&ctl->lock);
			return 0;
		}
		ord_beeper_apply(ctl, true);
		mutex_unlock(&ctl->lock);

		msleep(ORD_BEEPER_TEST_MS);

		mutex_lock(&ctl->lock);
		if (ctl->state_enabled)
			ord_beeper_apply(ctl, false);
		mutex_unlock(&ctl->lock);
		return 0;

	case ORD_GPIO_IOC_BEEPER_FREQ: {
		/* 0: the stock tone; else 50 Hz .. 20 kHz */
		unsigned long hz = arg;

		mutex_lock(&ctl->lock);
		ctl->period_ns = hz ? div_u64(1000000000ULL, clamp_val(hz, 50, 20000)) : ORD_BEEPER_PERIOD_NS;
		if (ctl->on)
			ord_beeper_apply(ctl, true);
		mutex_unlock(&ctl->lock);
		return 0;
	}

	default:
		/* Accept other stock 'x'-magic cmds as benign no-ops for now. */
		if (_IOC_TYPE(cmd) == ORD_GPIO_IOC_MAGIC)
			return 0;
		return -ENOTTY;
	}
}

static const struct file_operations ord_gpio_ctl_fops = {
	.owner		= THIS_MODULE,
	.unlocked_ioctl	= ord_gpio_ctl_ioctl,
#ifdef CONFIG_COMPAT
	.compat_ioctl	= ord_gpio_ctl_ioctl,
#endif
	.llseek		= noop_llseek,
};

static struct miscdevice ord_gpio_ctl_misc = {
	.minor	= MISC_DYNAMIC_MINOR,
	.name	= "ord_gpio_ctl",
	.fops	= &ord_gpio_ctl_fops,
};

static int ord_gpio_ctl_probe(struct platform_device *pdev)
{
	struct ord_gpio_ctl *ctl;
	int ret;

	ctl = devm_kzalloc(&pdev->dev, sizeof(*ctl), GFP_KERNEL);
	if (!ctl)
		return -ENOMEM;

	mutex_init(&ctl->lock);
	ctl->state_enabled = false;
	ctl->period_ns = ORD_BEEPER_PERIOD_NS;

	ctl->pwm = devm_pwm_get(&pdev->dev, NULL);
	if (IS_ERR(ctl->pwm))
		return dev_err_probe(&pdev->dev, PTR_ERR(ctl->pwm),
				     "failed to get beeper PWM\n");

	ord_beeper_apply(ctl, false);

	ord_gpio_ctl_dev = ctl;
	ret = misc_register(&ord_gpio_ctl_misc);
	if (ret) {
		ord_gpio_ctl_dev = NULL;
		return dev_err_probe(&pdev->dev, ret,
				     "failed to register ord_gpio_ctl misc device\n");
	}

	platform_set_drvdata(pdev, ctl);
	dev_info(&pdev->dev, "registered /dev/ord_gpio_ctl (beeper PWM)\n");
	return 0;
}

static void ord_gpio_ctl_remove(struct platform_device *pdev)
{
	struct ord_gpio_ctl *ctl = platform_get_drvdata(pdev);

	misc_deregister(&ord_gpio_ctl_misc);
	if (ctl) {
		mutex_lock(&ctl->lock);
		ord_beeper_apply(ctl, false);
		mutex_unlock(&ctl->lock);
	}
	ord_gpio_ctl_dev = NULL;
}

static const struct of_device_id ord_gpio_ctl_of_match[] = {
	{ .compatible = "rigol,ord-gpio-ctl" },
	{ /* sentinel */ },
};
MODULE_DEVICE_TABLE(of, ord_gpio_ctl_of_match);

static struct platform_driver ord_gpio_ctl_driver = {
	.driver = {
		.name = "ord_gpio_ctl",
		.of_match_table = ord_gpio_ctl_of_match,
	},
	.probe = ord_gpio_ctl_probe,
	.remove = ord_gpio_ctl_remove,
};
module_platform_driver(ord_gpio_ctl_driver);

MODULE_AUTHOR("OpenDM858");
MODULE_DESCRIPTION("Rigol DM858 ord_gpio_ctl beeper (stock-compatible ioctl subset)");
MODULE_LICENSE("GPL");
