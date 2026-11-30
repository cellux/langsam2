(deftype Point [x y])
(deftype Point3 Point [z])

(let [p (Point3 {:x 1 :y 2 :z 3})]
  (list (isa? p Point3) (isa? p Point) (isa? p Int)))
