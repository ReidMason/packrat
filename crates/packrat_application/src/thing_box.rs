/// The box around a thing in a photo, as fractions of the photo's width and height.
#[derive(Debug, PartialEq, Copy, Clone)]
pub struct ThingBox {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

impl ThingBox {
    /// Room on each side of a crop, as a share of the box. Makes up for boxes that are a bit tight.
    const MARGIN: f64 = 0.05;

    /// `None` if the box is empty, reversed or not entirely inside the photo.
    pub fn new(left: f64, top: f64, right: f64, bottom: f64) -> Option<Self> {
        let fits = |start: f64, end: f64| 0.0 <= start && start < end && end <= 1.0;
        (fits(left, right) && fits(top, bottom)).then_some(Self {
            left,
            top,
            right,
            bottom,
        })
    }

    /// Adds the margin, as far as the photo reaches.
    pub fn with_margin(self) -> Self {
        let (x, y) = (
            (self.right - self.left) * Self::MARGIN,
            (self.bottom - self.top) * Self::MARGIN,
        );
        Self {
            left: (self.left - x).max(0.0),
            top: (self.top - y).max(0.0),
            right: (self.right + x).min(1.0),
            bottom: (self.bottom + y).min(1.0),
        }
    }

    pub fn left(&self) -> f64 {
        self.left
    }

    pub fn top(&self) -> f64 {
        self.top
    }

    pub fn right(&self) -> f64 {
        self.right
    }

    pub fn bottom(&self) -> f64 {
        self.bottom
    }
}
