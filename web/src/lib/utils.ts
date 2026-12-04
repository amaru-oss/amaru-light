import { clsx, type ClassValue } from 'clsx'
import { extendTailwindMerge } from 'tailwind-merge'

// The type roles of foundations.css (text-control, text-label …) are font
// sizes; without this, tailwind-merge takes them for colors and drops them
// next to a text color.
const twMerge = extendTailwindMerge({
  extend: {
    theme: {
      text: [
        'display',
        'title',
        'heading',
        'subheading',
        'body-lg',
        'body',
        'body-sm',
        'control',
        'label',
        'caption',
        'code',
      ],
    },
  },
})

export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs))
}
