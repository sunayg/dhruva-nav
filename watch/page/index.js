// SPDX-License-Identifier: GPL-3.0-or-later
import { createWidget, widget, align } from '@zos/ui'
import { getDeviceInfo } from '@zos/device'

// Skeleton page: the app name, centred, 64 px (Zepp minimum is 24 px;
// this page's rule is 48 px or more). Kept well inside the round screen.
Page({
  build() {
    const { width, height } = getDeviceInfo()
    const boxW = Math.floor(width * 0.7)
    const boxH = 96
    createWidget(widget.TEXT, {
      x: Math.floor((width - boxW) / 2),
      y: Math.floor((height - boxH) / 2),
      w: boxW,
      h: boxH,
      text: 'Dhruva',
      text_size: 64,
      color: 0xffffff,
      align_h: align.CENTER_H,
      align_v: align.CENTER_V
    })
  }
})
